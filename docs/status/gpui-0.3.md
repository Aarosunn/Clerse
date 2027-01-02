# Clerse on gpui 0.3.0: where the port stands

Branch `gpui-0.3`, from `cruise` at 57463af7. The copy is in `crates/vendor/gpui-0.3`; its `CLERSE.md` lists our changes.
The old copy stays in `crates/vendor/gpui` to compare with. The app moves only if 0.3.0 is at least as fast and as light.

**It is meant to go into `cruise`** (the owner, 25 Dec 2026), on Linux, once "Changed tests" and "What fails" have been seen and agreed. A run of an
older build hung the Intel chip, and the cause is not proven (see "The hang"); 200 dragging runs since then went well.

**The way back.** The last commit of `cruise` without 0.3 is 4b016ed41. In the repository, beside the newest version:

    git worktree add ../clerse-gpui-0.2 4b016ed41 && cd ../clerse-gpui-0.2 && cargo build --release && .target/release/clerse

0.3 changes nothing in the database or the protocol, so both read the same data; run one at a time.

## Numbers

Night of 25 Dec 2026, Intel chip, `perf.sh`, full LTO builds, two runs for each scenario: 0.2.2 at 57463af7 against 0.3.0 at
b6e001a4. The first of two turns; the second one ended in the hang. Other agents may have been at work, so small differences in
time mean nothing. Today's branch is newer (index checks in the shaders, full frame rate) and was not measured on a chip.

| | idle | long-chat | tiles-20 | stream | drag | zoom |
|---|---|---|---|---|---|---|
| Memory at the end, MB, 0.2.2 | 46.6 | 55.8 | 56.6 | 55.2 | 70.8 | 68.2 |
| Memory at the end, MB, 0.3.0 | 51.4 | 57.6 | 59.8 | 57.5 | 73.4 | 75.7 |
| Frame p50 / p95, ms, 0.2.2 | .09 / .15 | .07 / .14 | .14 / .20 | .11 / .17 | .12 / .26 | .10 / .20 |
| Frame p50 / p95, ms, 0.3.0 | .14 / .22 | .09 / .15 | .15 / .21 | .07 / .15 | .09 / .23 | .10 / .25 |
| CPU per frame, ms, 0.2.2 | 2.86 | 3.12 | 2.62 | 3.86 | 2.70 | 2.62 |
| CPU per frame, ms, 0.3.0 | 4.62 | 3.84 | 2.94 | 2.66 | 2.38 | 2.84 |
| Start to first frame, ms, 0.2.2 | 28 | 30 | 29 | 32 | 28 | 23 |
| Start to first frame, ms, 0.3.0 | 22 | 28 | 29 | 33 | 26 | 24 |
| Allocations per frame, 0.2.2 | 795 | 1822 | 717 | 1513 | 1038 | 1409 |
| Allocations per frame, 0.3.0 | 605 | 1530 | 746 | 1454 | 935 | 1214 |

0.3.0 holds 2 to 7 MB more, the binary is 37.5 MB against 28.5 MB, and time is about equal. In idle it drew 30 frames a second,
as the window had no focus; changed in 547567a3. **Graphics memory of 0.3.0: not measured.** 0.2.2 holds 160 MB for an empty
window.

## The hang

25 Dec 2026, i9-13900H (Intel graphics), kernel 7.4.0-2-cachyos, mesa 26.3.3. The command, second turn, scenario drag, run 2:

    PERF_RUNS=2 PERF_NO_BUILD=1 CARGO_TARGET_DIR=.runs/target-gpui03-bins/030 .runs/wt-gpui03/dev/scripts/tools/perf.sh <out.json>

- 04:14:24 the run starts.
- about 04:14:39 a job of `clerse` stops moving: the kernel reports it at 04:14:49, and it does so after 10 s of waiting
  (`CONFIG_DRM_I915_FENCE_TIMEOUT`).
- 04:14:44 the chip answers nothing any more: render, gt and all video parts ("forcewake ack").
- 04:20:49 the reset fails ("device wedged"), 04:21 the desktop is gone.

So our frame was stuck first, and the chip went silent some 5 s later. Before it the same binary had drawn all six scenarios in the
first turn, and builds of 0.3.0 some 57 runs that night. Five earlier boots show no such line. The laptop had slept four times
since its start. Kernel logs: `~/.cache/clerse-gpu-hang/`.

**The cause is not known.** That 0.3.0 set it off is likely: its job was the first to be stuck.

- Proven, about the binary that hung (b6e001a4): its shaders had no index checks (since d5e6be42 they have), and wgpu's errors went
  nowhere (since 8c86b917: the log). The one loop of a shader whose length comes from a buffer, `curve_count` in `fs_path_tile`, keeps
  a GPU busy for more than a minute with a damaged count; since 52b4f707 it ends at the end of the list, with a test that failed first.
- For that loop as the cause: a job that never ends is what the log shows first. Against it: the count is the length of a list the CPU has
  just filled (`path_winding.rs`, `append_to`), in drag too, so a wrong one needs damaged memory or a read at a wrong place, and no
  run with checks saw either. And the kernel can as a rule stop a job that is only endless; here the whole chip was lost.
- Not found: a buffer or picture changed or freed while a submitted frame uses it. wgpu holds them until the frame is done.
- A guess: the driver, the firmware or the power state of the chip, set off by what 0.3.0 does and 0.2.2 does not (a depth buffer,
  other barriers, more submissions). The web shows no report that matches.
- With validation on lavapipe, checks of memory order and GPU-assisted checks in turns: the binary that hung, 40 runs, 24 of them
  drag, no error. The new build 86fe316d: 30 runs, 20 of them drag, no error in the shaders and draws that go to a chip; ten of
  them also compared each draw and path tile with what was written, 2506 frames, all in range. 0.2.2: 4 drag runs, one harmless
  error each at the start (a structure the driver does not know).
- What these runs cannot show: a test made to read past a buffer on purpose crashed under the GPU-assisted check and was not
  reported, so it is not shown that such a read would have been found.
- A clean run on lavapipe does not clear the Intel driver: lavapipe has its own compiler, memory and no power states.

What is not checked in a release build: wgpu does not read the compiled SPIR-V, and the Vulkan validation layer is off.
`CLERSE_GPU_CHECKS=<file>` switches both on, and writes each frame before it is submitted and after the GPU has finished it. **With it
other shaders are drawn with:** wgpu compiles them at the start, and the layer calls them invalid (VUID-StandaloneSpirv-None-10684, a
known fault of wgpu, issue 7696, which wgpu-hal keeps out of the log). The compiled ones in the binary are valid, also those of the
binary that hung. So a good run with the checks says nothing about the shaders without them.
The layer: Arch package `vulkan-validation-layers` 1.4.370.0-1, sha256
9601d0e3afed463c1bc5e2bfdc6868116eaaf7d7c9fb810e6dc26dd1e4b3288c, only unpacked in `.runs/vulkan-layers`, not installed.

## The first run on a real chip

One step at a time, and after each one `journalctl -k -b` is searched for "forcewake", "GPU HANG" and "Fence expiration". Any hit
ends it. All work is saved first.

1. `perf.sh --cpu` has passed for exactly this binary (the guard compares its sha256). Done on 26 Dec for 6f180cfbb, full LTO, sha256
   of `clerse` 4e6710c30bdc689189c585cc8b72bef69315d70540791e6163c187a1ccab3ad5. **The first run, for the owner at the laptop,** in
   the worktree of this branch:

       PERF_BIN_DIR=../target-gpui03-bins/6f180cfbb/release dev/scripts/tools/perf.sh --gpu-i-am-here /tmp/first.json idle

   A newer binary needs a CPU pass of its own.
2. The NVIDIA chip, as the desktop does not draw on it: `perf.sh --gpu-i-am-here <out> idle` with `CLERSE_GPU_CHECKS=<file>`, then the
   other scenarios one by one, drag and zoom last; then the same without checks.
3. 0.2.2 the same way, as a control.
4. Intel last, in the same order. The night's binary went through drag three times before it hung, so one good run proves little:
   drag at least 20 times, for each version.
5. Only then numbers, five runs each, in turns: the table above again; what the index checks cost (b6e001a4 against its next
   build, or `build.rs` with `Unchecked`); graphics memory of both versions for an empty window, tiles-20 and zoom, against the
   160 MB of 0.2.2 (`drm-total-*` in `/proc/<pid>/fdinfo` on Intel, `nvidia-smi` on NVIDIA).

## On the Intel chip, 25 Dec 2026, 14:12 to 15:00

Build 86fe316d, allowed by the owner for this once. No graphics error in 31 runs while the laptop was in use (six with checks, 21 of
drag) and in 30 more on a quiet laptop. **That does not clear it:** some 57 runs of 0.3 went well in the night before the hang.

Quiet, 0.2.2 (cruise 592ac5d11) and 0.3 in turns in the same box, medians of 5, 0.2.2 -> 0.3:

| | idle | long-chat | tiles-20 | stream | zoom | drag |
|---|---|---|---|---|---|---|
| CPU ms per frame | 2.25 -> 1.70 | 2.86 -> 1.86 | 2.35 -> 1.84 | 2.50 -> 2.01 | 2.49 -> 2.41 | 2.00 -> 2.17 |
| start-up, ms | 26 -> 18 | 23 -> 18 | 22 -> 17 | 24 -> 18 | 30 -> 18 | 25 -> 23 |
| app memory (RSS), MB | 53.6 -> 55.7 | 62.0 -> 62.7 | 63.0 -> 64.2 | 61.4 -> 61.3 | 74.0 -> 78.8 | 76.5 -> 76.8 |

An empty window at rest, `compare.sh`, medians of 3:

| | 0.2.2 (92051e79c) | 0.3 | 0.2.2 with the memory work (b831bc4ba) |
|---|---|---|---|
| memory in all, MB | 215 | 151 | 137 (once 174) |
| of that graphics | 160 | 91 | 77 (once 112) |
| CPU, % of one core | 0.60 | 0.04 | 0.61 |

CPU per frame varies much between runs of one build (idle, 0.2.2: 1.83 to 4.05). Why 0.3 rests so quietly was not looked into.
**200 dragging runs in a row** (15:03 to 16:04, build 86fe316d, `drag`, the scenario of the hang): all ended well, no graphics error
in the kernel log, app memory did not grow from run to run. The night's build hung once in about 58 runs; a build with that same rate
would get through 200 with a chance of about 3 %. So the changes since (52b4f707, d5e6be42) probably removed the cause, or made it
much rarer; which of them, and why, is not proven.

Raw results: `~/.cache/cruise-night/quiet/` and `intel/` on the owner's laptop.

## On the NVIDIA chip, 25 Dec 2026, 10:55 to 11:15

Build 86fe316d. With checks: six scenarios once, about 4,000 frames, no fault. Without: each scenario three times and drag ten times
more. No graphics error in the kernel log. The cause of the hang on Intel is still not proven, and 0.3 has not been on Intel since.

Against 0.2.2 (cruise 592ac5d11) in the same box, as a run outside it starts slower and takes more memory. Medians of 3, 0.2.2 -> 0.3:

| | idle | long-chat | tiles-20 | stream | drag | zoom |
|---|---|---|---|---|---|---|
| CPU ms per frame | 3.86 -> 3.21 | 2.42 -> 2.27 | 2.30 -> 2.33 | 2.62 -> 2.83 | 2.08 -> 2.32 | 2.95 -> 2.41 |
| start-up, ms | 206 -> 157 | 194 -> 149 | 189 -> 146 | 191 -> 149 | 201 -> 152 | 204 -> 151 |
| app memory (RSS), MB | 281 -> 197 | 288 -> 204 | 290 -> 204 | 287 -> 203 | 303 -> 220 | 300 -> 222 |

Graphics memory by `nvidia-smi`: 131 -> 61 MB (0.2.2 with smaller blocks, f47fcea35: 81). RSS holds much of NVIDIA's driver here, so
it says nothing about Intel. CPU per frame differs by up to 50 % between runs of one build: no difference is shown there.
Raw results: `~/.cache/cruise-night/nvidia/` on the owner's laptop.

## The patches of 0.2.2, one by one

"Ported": works as in 0.2.2, and the app's tests of it pass unless listed under "What fails".

| Patch of 0.2.2 | On 0.3.0 |
|---|---|
| Layers: cached views placed again, scaled in a zoom, faded, clipped (`layer.rs`, `scene/layers.rs`) | ported |
| `kept` and `live` elements, element states in the window, lines taken with a kept part | ported |
| Flat bounds tree | not ported: 0.3.0's own tree in three tiers, with our `max_order_in`, `insert_span` and `insert_at`. Its speed for a thousand lines painted downwards, which the flat one was made for, was not measured |
| Orders of a layer, shadows under what comes later | ported, with 0.3.0's order by kind |
| `join_quads` | gone: 0.3.0 puts boxes in one draw call by its order by kind |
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
| `scroll_to_item` in the first frame of a list | 0.3.0 has it; the test that came with it (`the_list_of_many_chats_stays_in_the_window_and_shows_its_row`) passes |
| Keys before a keymap | ported; 0.3.0 still ends the app there. A key held while the keymap goes no longer repeats on (read, not tested) |
| The GPU opened on a thread | not ported: wgpu needs the window first, and all before it takes 3 ms |
| Shaders compiled beside the first frame | differently: compiled to SPIR-V when the app is built, eight pipelines on threads |
| Window opaque from the start | ported |
| `Triangles`, `Path::of_triangles`, `path_pictures`, path vertices, path textures, `drawn_area` | gone: outlines are filled on the GPU, no triangles |
| Pinch, files from the clipboard, `ExternalPaths`, file drag that leaves | 0.3.0 has it |
| Ellipsis in a flex row, icu line ends | 0.3.0 cuts at the right width; our rule for line ends is put back |
| Assets notify every view, tooltips that go, `DeferredDraw::rem_size`, cheap `GlobalElementId`, empty `FontFeatures`, embedded fonts in place, atlas textures in use, `reuse_subtree` | 0.3.0 has it |
| cosmic-text's `shape-run-cache` and its trimming | not needed: our line cache holds the lines, and there is no cache to trim |
| Paths of one draw order in one picture, so nothing shows between two that touch | differently: `Path::parted_at` marks the border, and a pixel on it belongs to one of the two. Where it meets the outline a pixel can be up to a third denser |
| Six picture formats | the eight `ImageFormat` names now, 0.3.0 builds 15 |
| taffy: two measurements less, a cache that forgets | 0.16.1 has the first two; the third was not compared line by line |

## When the driver of the display's chip does not start

As in 0.2.2: the app starts again with every Vulkan driver, so it ends on the other chip's, and says so. Until 25 Dec this copy tried OpenGL and
drawing on the CPU before that. Those come last, in the second start, after a warning. Seen in the app without a chip in reach, with a
file in the place of one: "trying every driver" came first, then the warning. That is for the start only: an open window that lost its
chip tries the same driver again with each frame.

## What the guard refuses once this is the normal build

`dev/scripts/lib/gpu-guard.sh` is not changed. For it a build over wgpu is never known, so on the laptop each new build of `clerse`, by
its sum, needs a run of `perf.sh --cpu`, and then a person who starts it on the NVIDIA chip once with `--gpu-i-am-here`:

- `perf.sh`, `shot.sh`: take `--cpu` at any time. Without it they refuse a new build until both steps are done.
- `e2e.sh`, `rows.sh`, `full.sh`, `soak.sh`, `crowd.sh`, `break.sh`, `cut.sh`, `two.sh` and the real tests with a window (all through `lib/live.sh` or `shot.sh`)
  have no switch of their own: refused until both steps are done, then on the NVIDIA chip only.
- `update.sh`: refused where a chip is in reach, as the app is replaced while it runs. Runs where no chip is in reach, on the server too.
- Not touched: `checks.sh`, which opens no window, the server and GitHub, where no chip is in reach, `gpui.sh`, `observe.sh`, `just run`, and the app started by hand.

## New in this copy

See "Only here" in the `CLERSE.md` of the copy: Vulkan tried alone, shaders compiled at build time, fewer command buffers in
`wgpu-hal`, boxes not cut in five, line heights with their fraction, hover that follows the pointer only.
In the app: grey letters (`main.rs`), because 0.3.0 takes the desktop's word and drew coloured edges.
Also there: full frame rate always. 0.3.0 draws 30 frames a second in a window without the focus and in the desktop's power-saver
mode; it would save power while a reply streams behind another window. The two `*_frame_interval: None` keep 0.2.2's way.

## What fails

The app: nothing. The three tests of unsent text that failed by chance (6, 50 and 1 of 50 runs under load) did so because the test
scheduler of 0.3.0 stops a test when another thread wakes a task, and our `Keeper` writes on its own thread. The tests now hand on
what it says from their own thread (`Heard` in `tests/unsent.rs`); no assertion changed, no wait is longer, `allow_parking()` is not
used. 50 runs of each under load: no failure.

The tests of gpui, its Linux part and its renderer (`dev/scripts/test/gpui.sh`, part `gpui` on GitHub): nothing. Five of gpui's
own wanted what we do otherwise on purpose; agreed by the owner on 26 Dec 2026, they check our way now, and each says so:

- `default_hover_listener_ends_after_key_press`: a key ends every hover until the pointer moves. Ours: only the pointer does. With
  0.3.0's way a key drew the whole window, and the release of a held button was lost.
- `test_fractional_padding_does_not_make_a_fitting_container_scrollable`, `border_widths_to_taffy_use_stroke_snapping`: sizes are
  rounded to whole pixels in the layout. Ours: only where they are drawn, or text and boxes jump during a zoom.
- `test_cached_reuse_keeps_entity_subscriptions`: a view with an open popup is taken over from the last frame. Ours: it is rendered in
  each frame while the popup is open, as in 0.2.2 (`layer.rs`, "Not kept"). Costs work, shows nothing wrong.
- `cached_view_follows_inherited_opacity`: a kept view is rendered again when what is around it fades. Ours: the finished picture is
  drawn paler, without a render.

## Changed tests

For the owner to look at.

### Of the app

What the first three checked does not exist in 0.3.0:

- `the_triangles_of_a_moving_body_fill_it_and_the_idle_ones_last` (`mark.rs`) is gone: it added up triangles and counted kept cuts, and
  0.3.0 fills outlines on the GPU, without either.
- `shaped_lines_are_forgotten` (`memory.rs`) watched cosmic-text's cache of words, which is off in 0.3.0. It checks now that nothing at
  all stays when the window's lines go.
- `dropping_an_image_draws_the_window_again_from_its_layers` (`layers.rs`) is `a_dropped_picture_stays_until_no_layer_shows_it` now. The
  third draw was needed as 0.2.2 freed a picture that the last frame still named. 0.3.0 keeps it; that is what is checked.
- `zoom_places.rs`: `MEAN_OF_ROUNDING_AT_REST` is gone. It took back that 0.2.2 rounds letters down at rest; 0.3.0 rounds to the
  nearest pixel. The limits are the same.
- `the_wheel_while_a_tab_is_held_scrolls_the_chat_under_it`: looks for the label of the lone tab in its second round. 0.2.2 never
  forgot the names of earlier frames, so the test found a tab that was no longer drawn.
- `the_box_is_21_px_for_one_row_63_for_three_and_stops_at_110`: the box has a parent, as in the app. 0.3.0 stretches the root of a
  window to the window.
- Five tests of unsent text hear the keeper through `Heard`, see "What fails"; assertions and waits are the same:
  `a_closed_window_leaves_its_text_to_the_next_app`, `a_camera_that_rests_is_saved_when_the_window_closes`,
  `a_window_that_would_lose_its_text_says_so_before_it_closes` (`unsent.rs`), `the_last_words_in_a_note_are_there_in_the_next_app`,
  `a_saved_note_is_in_the_kept_file_at_once` (`notes.rs`). For it `keep_unsent_in(dir)` became `keep_unsent_with((keeper, said))`: app and tests
  use the same one, and the app starts the keeper in the same line.
- `a_working_eye_is_filled_from_one_corner_and_a_wavy_one_is_not` (`mark.rs`) is `a_working_eye_is_filled_to_its_outline_in_every_pose`:
  0.2.2 chose between two ways to fill, 0.3.0 has one. The new one fills the same 4,000 poses with the code that draws them.
- Tests that came with the merge of 27 Dec, assertions and limits as they were: `next_app_on_disk` and two tests of notes (`notes.rs`)
  hear the keeper through `Heard`, too. The tests of the many-coloured mark (`mark_look.rs`) make the triangles that 0.2.2 filled a
  shape with by themselves (lyon, for the tests only), as 0.3.0 fills without any. Counted as 0.3.0 sees it, in lines, the slices of a
  mark at rest are 1.33 times those of a mark of one colour.
- `the_mark_of_a_chat_has_the_colours_of_its_cli` (same merge) expects one draw order for Claude's mark, not two: 0.3.0 gives shapes of
  one kind that overlap one place. `the_context_window_names_the_model_of_its_numbers` looks at the heading while the window is open,
  at both picks; it looked after it had closed, and 0.2.2 never forgot a name.
- Two tests that came with `cruise` have 0.3.0's names (`max_offset().y`, a key as `&'static str`), nothing else.
- Four tests that came with `cruise` in the evening of 25 Dec (`a_reply_let_go_over_free_space_stands_still_until_its_note_is_there`,
  `a_refused_reply_goes_back_into_its_message`, `a_reply_goes_back_into_its_message_when_the_connection_is_lost`,
  `a_note_made_before_the_connection_broke_stands_where_it_was_let_go`) pull a reply that now has a text. It had none, so its row was
  0 px high, and only 0.2.2 counts the lower edge of a box as inside it. The assertions are the same.
- The tests of notes wait until the card has come up (`note_with` in `notes.rs`). A card rises by 8 px as it opens; two tests of
  checkboxes took the box's place before that and clicked there again after it, 16 px under the top of a box 16 px high. Only 0.2.2
  counts that lower edge as inside. The assertions are the same.
- New: `a_screen_reader_costs_no_render_where_accessibility_is_off` (`layers.rs`), and `words_and_signs_stand_on_one_line_wherever_it_is`
  (`formula_tests.rs`): signs of a formula are put on whole pixels by our own code, which rounded down as 0.2.2 did, and now to the
  nearest as 0.3.0 does with the words beside them.

### Of our patches, in gpui's copy

Every test that the copy of 0.2.2 has and this one has not. Thirteen more were 0.2.2's own: eight are for macOS and Windows, four for
code that 0.3.0 has rewritten (`line_wrapper.rs`), one in `tests/`, which crates.io leaves out.

| Test | Now |
|---|---|
| `system_fonts_are_taken_when_a_character_needs_them`, `a_character_no_font_has_is_looked_for_once`, `a_line_at_another_size_is_scaled_not_shaped`, `a_line_at_another_width_is_wrapped_not_shaped` | ported on 25 Dec, in the renderer (`cosmic_text_system.rs`), with IBM Plex in place of Geist |
| `a_span_takes_orders_in_a_row` | ported on 25 Dec (`bounds_tree.rs`) |
| `a_line_of_known_words_is_as_if_shaped_anew` | gone with cosmic-text's cache of words, which is off |
| `orders_are_those_of_a_comparison_with_all`, `sorted_boxes_make_no_chain` | gone with the flat tree; 0.3.0 checks its own against a comparison with all |
| `a_quad_joins_the_quads_under_it_and_nothing_else` | gone with `join_quads` |
| `what_overlaps_is_drawn_as_it_was_painted` | 0.3.0's `test_random_iterations` checks the order by kind the same way |
| `the_place_of_a_removed_picture_is_used_again` | 0.3.0's `remove_deallocates_tile_space_for_reuse`, run since 25 Dec |
| `what_a_window_paints_with_goes_once_it_is_still`, `after_a_single_frame_it_goes_as_soon` | gone with the pictures that paths were painted into |
| `the_triangles_of_an_outline_fill_it_until_one_turns_over`, `a_path_shares_its_triangles_wherever_it_is_painted`, `a_path_reaches_to_whole_pixels_but_not_over_its_mask`, `no_pixel_is_copied_twice`, `batches_of_paths_share_a_picture_unless_they_share_a_pixel`, `a_layer_that_moves_or_scales_copies_no_vertex` | gone with triangles, vertices and those pictures |

In `scene/layers.rs` the expected orders are lower (2, 2, 3, 3 is 1, 1, 1, 1): boxes that overlap share a place by 0.3.0's order by kind.

## What looks different

Pictures of all 129 fixtures and gallery pages of both versions, compared with a pixel of play for each letter:

- The tab of a window that has room shows its whole title and its age ("Survive a daemon restart 1 h ago"). 0.2.2 cuts the
  title and leaves the age out, though there is room.
- Letters stand up to a pixel lower: rounded to the nearest pixel, not down. `->` is a ligature in the text font.
- "the..." where 0.2.2 leaves a space before the dots.
- Figures, 27 Dec 2026: the thin borders of their boxes have their full colour on all four sides; 0.2.2 drew some of them paler.
  Formulas (at four window sizes), walkthroughs, a figure's card and its btw panel look the same but for the letters above.

## Work counted (`perf-gate.sh`)

Against the baseline of 0.2.2. On 28 Dec 2026 the owner said yes to the counts of 0.3.0 as the new one, so `perf-gate.sh` compares with
those now. **He accepted eight worse counts at these numbers on 27 Dec 2026:**
those of 6f180cfbb, below. Counted again after the merge of `cruise` at fec686f05, beside that `cruise` on 0.2.2:
Since then 19 limits have moved because of the section header, nine up and ten down, with the owner's yes (1 Jan 2027).

- Seven are at the numbers he accepted. Lines shaped in large-ask are 357, not 356: `cruise` itself went from 348 to 349.
- Glyph pictures in zoom-tiles are 65, not 60, on both versions: `cruise` changed it. Allocations in stream rose there too (136185), not with 0.3 (107677).
- Draw calls in long-chat are 1320 as in the baseline, but `cruise` on 0.2.2 is down to 1200: the 120 more for paths, which are accepted, show there now.

- **Draw calls:** drag 1764 -> 1824 and stream 1290 -> 1430, those of them for paths in drag 692 -> 738, long-chat 480 -> 600 and
  stream 525 -> 595. 0.3.0 gives what overlaps the same place in the order if its kind may stand there, so paths that had one
  place in 0.2.2 have several. To join them again takes a second pass over the finished scene, which puts a primitive into an
  earlier batch of its kind if nothing between the two touches it: a comparison of areas for each batch in each frame. Not built.
- **Lines shaped:** long-chat 103 -> 124, large-ask 348 -> 356. In 0.2.2 some lines of the window's first drawing were never let go, not even after
  they had scrolled away twice; so they did not count when they came back (traced line by line). 0.3 frees them and shapes them once when they come into sight, as every
  other line in both versions.
- **Glyph pictures:** stream 11 -> 12. A letter has up to four pictures, by the quarter of a pixel it stands on. 0.3.0 rounds to the
  nearest quarter, so all four of the smallest size come up; in 0.2.2 one did not. Four is the end.
- Allocations in idle were 0 -> 721: 0.3.0 made a new flag for its empty arena at the end of each update. Fixed (`arena.rs`).
- Less: allocations everywhere else, by 8 to 38 %; draw calls in tiles-20, zoom, zoom-tiles, large-ask and large-views, by 9 to 27 %;
  lines shaped in zoom (124 -> 74).
- Found by it and fixed: text whose measurement 0.3.0 hands on lost its lines and was shaped again in each render (stream 137 lines).

## Graphics memory: the fixes of 0.2.2 (branch `gpu-memory`) and 0.3

| In 0.2.2 | In 0.3 |
|---|---|
| Memory taken in the sizes needed, not in blocks of 8 to 64 MiB (our blade) | has it: wgpu is told to spare memory (`MemoryHints::MemoryUsage`) |
| The two pictures paths are painted into go 2 s after the last frame | there are none: outlines are filled where they are drawn |
| The mark of an empty chat rests after 15 s | ported; the input that ends the rest also wakes the platform |
| `CLERSE_GPU_MEMORY=<file>`, which `gpu-mem.sh <pid> <file>` reads | ported, in the same words, from wgpu's report of its allocator. A line comes after a frame, so what is freed at rest shows with the next one |

Only here, and never freed at rest: a depth picture of the window's size, 4 bytes for each pixel (6 MB at 1600 x 1000).

## Stand-ins

None is left that draws without its cache: layers, `kept` and `live` are the real ones since 5b16d2ba.

## Known gaps

- In 0.2.2 too: our rule for line ends broke Greek, Hebrew, Arabic and Hindi words in the middle. Fixed here only.
- A keyboard without a keymap that its keys could be read with (`no_keymap`) types nothing.
- On a computer with no graphics chip the app draws on the CPU and nobody is told: the log takes warnings only, and the one that
  was there ("no GPU with Vulkan, looking for one with OpenGL") spoke of a search that is not made there any more. A warning
  "drawing on the CPU" would be right for a user, and would make the guard refuse every CPU run. The owner decides.
- macOS and Windows: not looked at, not compiled. Their renderers do not know layers, dots or the shading of small letters.
- After a panic the app also ends with a segfault, as wgpu's surface outlives the Wayland display.
- The copy of 0.2.2, of its taffy and of blade are still in `crates/vendor`, used by nothing here.
- **Accessibility is off** (`main.rs`), as 0.2.2 had none: a screen reader gets nothing from Clerse. With it on, 0.3.0 would hand it an empty
  tree, as we name no element, and each cached view would be rendered in each frame while one runs. The owner decides if it comes one day.
- X11: compiled, never started.
