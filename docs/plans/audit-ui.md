# UI design audit: `clerse-ui` + `clerse-theme`

Date: 2026-11-29. Report only: no code was changed, nothing was committed.
Scope: `crates/clerse-ui`, `crates/clerse-theme` (GPUI 0.2.2), with extra attention on the
25 "run 4" commits (`git log 0a93854..HEAD`).

## How to read this

- **CONFIRMED** = I read the lines named and, where it says so, grepped every caller.
  **PLAUSIBLE** = inferred from the code; needs a measurement or a repro before acting.
- **Effort**: S = under an hour, M = half a day, L = more than a day (split it).
- **BP** = behaviour-preserving (yes = no visible change, tests should pass untouched).
- Line numbers are as of commit `bc51b1a`.
- **The tree moved under the audit.** While this was written, another session was adding
  uncommitted work to `derive.rs`, `views/window.rs`, `views/workbench.rs` and
  `clerse-theme/src/components/window.rs` (dragging and minimising Viewer windows:
  `UiState.win_pos`, `win_min`, `WinEvent::Grab/Minimise`, `Workbench.win_drag`). I did not
  touch it. It shifts line numbers in those files by up to ~120 and it repeats several
  patterns flagged below; see "In-flight work" near the end.

### Coverage and who verified what

Findings marked **(sub-audit)** were found by one of three parallel read-only sub-audits
(theme crate; tests; model/menu/Reader/fixtures) that I briefed and whose reports I merged.
I spot-checked the ones I say I spot-checked; the rest I am relaying, not vouching for
line by line.

| Area | Depth |
|---|---|
| `derive.rs`, `scene.rs`, `ui_state.rs`, `views/workbench.rs` (production part), `views/window.rs`, `views/live.rs`, `views/queue.rs`, `clerse-theme/src/motion.rs` | read in full by me |
| `views/reader.rs`, `views/canvas.rs`, `views/camera.rs`, `views/stream.rs`, `select.rs` | read in part by me (the sections cited) |
| `clerse-theme` (rest) | sub-audit |
| `state.rs`, `menu*.rs`, `reader.rs` (model), `*fixtures.rs`, `route.rs`, `select.rs`, `layout.rs`, `client.rs`, `main.rs` | sub-audit |
| Tests | sub-audit; the flaky test also read by me |
| **Not read by anyone**: `markdown.rs` beyond function lengths, the bodies of the `views/menu/*.rs` renderers, `views/input.rs`, `views/stats.rs`, `views/fit.rs`, `route.rs` internals | |

### Checks (run by the test sub-audit, not by me)

- `cargo test -p clerse-ui`: 3 runs, 296 passed, 0 failed (lib 260 in 57 s,
  `derive_scene` 32, `no_colour_literals` 2, `route_props` 2).
- `cargo clippy -p clerse-ui -p clerse-theme --all-targets -- -D warnings`: clean.
- Not run: `cargo test --workspace`, `cargo fmt --check`. The runs happened while the
  in-flight work above was landing, so treat the counts as "around `bc51b1a`".

## The short version

The UI works and its layering idea is sound (pure `Model` → pure `derive` → `Scene` → views).
Run 4 bolted ten features onto that in a day, and each one took the shortest local path. The
same seven causes explain most findings:

1. **Daemon text is parsed as state.** `"cancelled"`, `"denied"` are matched as substrings.
   One of them is a real mislabel bug today (C1).
2. **Thread items have no identity.** Everything is keyed by `(window, item index)`, and
   indices shift whenever tool lines fold. Run 4 worked around it in three places (C2).
3. **`Workbench` is the junk drawer.** 2,083 production lines, 32 fields, two modes
   (fixture / live) in one struct, and pure logic (queue, history, drafts) trapped behind
   gpui so it cannot be unit-tested (C3).
4. **Every feature added one more side channel** from `Workbench` into each window
   (`nodes`, `status`, `composer_ui`, `turn_times`, `queue`, `input`) and one more
   `HashMap` in `UiState`/`Live`, each keyed differently (I2, I3).
5. **The Reader is a second copy** of the canvas's composer/popover handling and half of its
   message drawing (I5).
6. **Tool names, key names and setting names are bare strings** repeated in many places
   (I7, I9, I10, I21).
7. **Old and dev-only code is still in the build**: a card-canvas model in `state.rs` that
   nothing draws, 14 theme builders only the gallery calls, and 3,900 lines of fixtures
   plus the gallery compiled into the shipped binary (I17, I18).

None of this needs a rewrite. The sequence at the end is ~40 small commits, most of them
deletions or moves.

---

## Critical

### C1. Tool rows are labelled from substrings of free text: a real mislabel

- **Where**: `derive.rs:902` (`tool_row`), `derive.rs:923-927` (`failed_edit`),
  `derive.rs:713-715` (`was_cancelled`), `state.rs:856` (`message == "cancelled"`).
  Daemon side: `clerse-daemon/src/permissions.rs:198` (`"User denied in Clerse"`),
  `claude.rs:603` (`"cancelled"`).
- **Problem**: a tool row shows `rejected` when `t.is_error && result.contains("denied")`.
  The intent is "the user denied it in Clerse", but any failed tool whose output contains
  the word matches: a Bash `Permission denied`, an `EACCES: permission denied` from an edit,
  a `git push` "access denied". Those show as *rejected by you* although you approved them.
  `failed_edit` uses the same test negated, so a real edit failure with "denied" in its
  message loses its "did not apply" banner. `was_cancelled` compares against the exact
  string `"cancelled"`: a daemon wording change silently turns every stop into a failure.
- **Why it matters**: this is the approval trail. The UI tells the owner something false
  about what he allowed, and the coupling to daemon wording is invisible (two crates, no
  shared constant, no test that ties them together).
- **Refactor** (two steps):
  1. *Now, UI + protocol constant only*: add `pub const CANCELLED: &str` and
     `pub const USER_DENIED: &str` to `clerse-protocol`, use them in the daemon and the UI,
     compare with `==` / `starts_with` on the whole daemon message instead of
     `contains("denied")`, and put the test in one `fn user_denied(t: &ToolCall) -> bool`
     in `derive.rs` (today the expression is written twice). Add one unit test with a
     `Permission denied` Bash result that must *not* read "rejected".
  2. *Proper fix, protocol change (hands-on, needs your review per CLAUDE.md)*: a typed
     reason on the wire, e.g. `ToolCall.outcome: Running | Ok | Failed | Denied` and
     `NodeContent.end: Done | Cancelled | Failed(String)`.
- **Effort**: step 1 S, step 2 M. **BP**: step 1 no (it fixes the mislabel), step 2 yes.
- **Status**: CONFIRMED by reading (logic and both string sources). The mislabel was not
  reproduced in a running app; whether Claude sets `is_error` for a failed Bash is the
  only assumption.

### C2. Thread items have no identity; five workarounds key by index

- **Where**: `derive.rs:82-91` (`Derived.node_of_item`, `request_of_item`, `cursor`, all
  keyed `(WinId, usize)`); `views/live.rs:46-50` (copies of the three maps on `Live`);
  `views/workbench.rs:699-708` (the `at(...)` closure that translates a cursor back to a
  node to see whether it "really" moved); `workbench.rs:901-906` (`nodes: Vec<Option<NodeId>>`
  rebuilt per window per sync); `views/window.rs:393-414` (`ItemKey = (i64, u8, usize)` with
  a `-(index+1)` sentinel and a 0/1/2 kind tag); `views/reader.rs:75-78` (a second
  `ItemKey = (Side, String, Option<i64>)` that uses the *title string* as identity);
  `views/live.rs:228-252` (`turn_times` walks the whole map backwards to find "last item of
  node").
- **Problem**: an `Item` in the `Scene` does not say which node it shows. So the views keep
  side maps from index to node, and every feature that folds or inserts items (tool lines,
  plan card, stopped tag) shifts the indices under them. Commit `3a612e9` ("key folds, bump
  animations and spacers by node, not item index") patched the symptom in the window and
  the Reader; the `at` closure in `refresh_canvas` is a third patch for the same cause.
- **Why it matters**: this is the bug class most likely to bite again, and the workaround
  code (sentinels, tags, reverse scans) is exactly what a beginner cannot debug.
- **Refactor**: give thread items their identity where they are made.
  `struct ThreadItem { key: ItemKey, node: Option<NodeId>, item: Item }` in `scene.rs`
  (fixtures pass `node: None` and a running counter for `key`). `derive::thread_win` already
  knows the node at every `push`. Then delete: `Derived.node_of_item`, the three map copies
  on `Live`, `ThreadWindow.nodes`, `window::item_keys`, the `at` closure, the reverse scan
  in `turn_times`, and replace `request_of_item` with a `request_id` field on
  `Item::Permission`. `win_of_node` stays (it is a real lookup).
- **Effort**: L. Do it in three commits: add the field (unused) → switch readers one at a
  time → delete the maps. **BP**: yes.
- **Status**: CONFIRMED (all seven sites read).

### C3. `Workbench` owns everything; pure logic is stuck behind gpui

- **Where**: `views/workbench.rs`, struct at 69-127 (32 fields), `impl` 129-1860,
  `render` 1950-2081 (129 lines), `canvas_frame` 1644-1747 (103 lines), `sync` 841-941
  (100 lines). 44 `live_ref()/live_mut()/Source::Live` checks and 9 `Source::Fixture`
  branches in production code.
- **Problem**: one struct is the fixture viewer, the live app shell, the camera controller,
  the composer session (drafts, history recall, held-message queue), the popover focus
  manager, the overlay painter and the key router. CLAUDE.md asks for "pure state/keymap
  logic separate from rendering so it is unit-testable"; the following are pure rules that
  today can only be tested through `TestAppContext`:
  - held sends: `pump_queue` 294-314, `queue_back` 317-324, `return_to_box` 335-353;
  - history recall: `recall` 503-538;
  - drafts per window: `move_draft` 948-983;
  - which keys are blocked: `model_key` 372-376 (`matches!(key, "y" | "a" | "n" | "N")`);
  - whether a click may answer a card: `click_decision` 1284-1305;
  - whether a popover may open: `can_open_popover` 1362-1371.
- **Why it matters**: the file is where every run-4 feature landed (+509 lines), so it is
  where the next ones will land too. 1,550 lines of slow gpui tests exist mostly because
  the rules cannot be reached any other way.
- **Refactor** (each its own commit, all moves):
  1. `ComposerSession { drafts, composer_win, history, recall, queue }` as a plain struct
     in `crates/clerse-ui/src/composer_session.rs` with methods that take and return
     `String`s (no `Entity`, no `cx`). `Workbench` keeps the `TextInput` entity and copies
     text in and out. Unit-test it directly; delete the gpui tests it replaces only after
     the new ones cover the same cases.
  2. `views/workbench/camera.rs`: `glide_to`, `step_glide`, `zoom_step`, `tidy`,
     `minimap_to`, `pan_by`, `fit_camera`, `rescale_scrolls`, `follow`, `home_win`
     (~300 lines) as a second `impl Workbench` block. Pure move.
  3. `views/workbench/overlays.rs`: `menu`, `add_project_overlay`, `help_overlay`,
     `splash_overlay`, `centred` (~200 lines). Pure move.
  4. Move the three "may this key/click act" predicates onto `Model` (they read only model
     fields plus `controls.open`).
  5. Decide whether fixture mode still earns its place in `Workbench` (see I15); if it
     stays, isolate it behind `Source` methods so the body stops matching on it.
- **Effort**: 1 = M, 2-3 = S each, 4 = S, 5 = M. **BP**: yes.
- **Status**: CONFIRMED (counts measured with grep/awk on the file).

### C4. `the_pointer_lights_grid_dots_on_bare_canvas_only` fails under load and under two env vars

- **Where**: `views/workbench.rs:2340-2402`; clock at `workbench.rs:123`, `:792-794`;
  `stream_on()` at `:53-58`; `views/stream.rs:89-131`; `clerse-theme/src/motion.rs:78-84`.
- **Root cause A (wall clock)**: the test "holds" time by assigning
  `t.clock = Instant::now() + 1h`, but its `frame_at` helper (`:2357`) sets
  `t.clock = Instant::now() - d`, which is a clock that *runs again*. `canvas_frame`
  (`:1655`) stamps dots at `now_ms()` during the draw; the `lit` closure (`:2346`) reads
  `now_ms()` again afterwards. Lit dots live `STREAM_LIFE_MS` = 700 ms. If the debug-build
  draw between the two reads is slow, the dots have expired and "dots are lit" (`:2372`)
  fails.
- **Root cause B (environment)**: `stream_on()` and `motion::disabled()` each cache an env
  var in a process-wide `OnceLock`. With `CLERSE_NO_MOTION=1` (the screenshot harness sets
  it) or `CLERSE_CURSOR=off` exported in the shell, `stream_point` returns `None` and the
  test fails every time, for a reason unrelated to the code.
- **Evidence** (sub-audit, ran it): alone it passes 5/5. Forty copies of the test binary in
  parallel on 20 cores: **21 of 40 fail**, all at line 2372; twenty in parallel: 0 of 20.
  With either env var set: fails every run; it is the only one of the 260 lib tests that
  does. No animation frames are involved (gpui's test window ignores frame requests).
- **Why it matters**: the project rule is "a task is done only when checks pass". A check
  that fails depending on machine load teaches everyone to re-run instead of read.
- **Smallest fix**: make time a value. Add `#[cfg(test)] frozen_ms: Option<f64>` to
  `Workbench`, returned first by `now_ms()`; the test sets 0 / 30 / 5000 instead of
  rewriting `clock`. Start `stream_on()` with `if cfg!(test) { return true; }`, the way
  `glide_ms` (`:43`) already special-cases tests. Do not loosen the assertion.
- **Effort**: S. **BP**: yes.
- **Status**: CONFIRMED. I read the mechanism independently; the sub-audit reproduced it.

---

## Important

### I1. Pulse animations re-render the whole workbench every frame while a turn runs

- **Where**: `clerse-theme/src/motion.rs:133-151` (`pulse`), used at
  `components/window.rs:173` (waiting tab), `:223` (waiting frame border, commit `9aa2b35`),
  `:275` (live pill breath), `:280` (waiting pill ping), `components/content.rs:355`
  (running tool spinner), `:508` (plan step "doing").
- **Problem**: `pulse` is gpui's `Animation::repeat()`. gpui's animation element calls
  `window.request_animation_frame()` on every layout (`gpui-0.2.2/src/elements/animation.rs:176`),
  which notifies the *current view* (`window.rs:1654-1657`), and a notified view marks all
  its ancestors dirty (`window.rs:1304-1318`). So while any chat has a live pill, a spinner
  or a waiting border, that `ThreadWindow` runs `draw` (item keys, every near item's
  markdown elements) **and** `Workbench::render` (`refresh`, `follow`, `canvas_frame`,
  chrome, minimap, line jobs) at display refresh rate, for the whole turn. The other
  windows stay cached.
- **Why it matters**: turns run for minutes. This is a continuous full-rate render of the
  two most expensive views to move one 6 px dot. The comment in `motion.rs` admits the
  repaint but says "it never re-derives a scene", which is true and beside the point.
  With the menu open it also runs I19's whole-workspace clone at frame rate.
- **Also** (sub-audit): a waiting window runs three unlinked repeat animations (`"wait-tab"`
  `window.rs:173`, `"wait-body"` / `"wait-sliver"` `:696, :779`, `"pill-ping"` `:280`);
  nothing in the theme stops them, they stop only because the canvas culls off-screen
  windows (`canvas.rs:354`). The spinner (750 ms + the same rotate closure) is written
  twice (`content.rs:355-360`, `:508-513`). `WAIT_PULSE_MS` sits in `tokens.rs` although
  `motion.rs:1` says it holds "the only durations". `wait_border` re-checks
  `motion::disabled()` because phase 0 is not its rest colour, which contradicts `pulse`'s
  own doc ("phase 0 must be its rest state"). `popover.rs:56-81` (`close_fade`, commit
  `81608f0`) is a second, hand-rolled animation path with `Instant::now()` and keyed state
  in a library whose `mod.rs:1` says "no entities, no state".
- **Refactor**: measure first with the existing `CLERSE_FRAME_STATS` during a long turn.
  Cheap and certain: one `motion::spinner(size, id)`, one pulse per waiting window instead
  of three, `WAIT_PULSE_MS` → `motion.rs`. If the measurement shows a real cost, the
  options are (a) paint the pulsing marks from the workbench's world canvas, where the dot
  stream is already painted, so no `ThreadWindow` is dirtied (the workbench still renders
  per frame, which then needs `canvas_frame` to be cheap: see M15); or (b) step the pulse
  at ~8 fps from a timer that notifies only when the phase bucket changes. I have not
  tried either; pick after the numbers.
- **Effort**: S for the cleanups, M for (a) or (b). **BP**: cleanups yes; (b) changes the
  look slightly.
- **Status**: mechanism CONFIRMED (gpui source read by me and by the sub-audit). Cost
  PLAUSIBLE: not measured.

### I2. Six side channels from `Workbench::sync` into every window

- **Where**: `views/workbench.rs:872-938`, `views/window.rs:351-391` (`ThreadWindow` fields
  `nodes`, `input`, `status`, `composer_ui`, `turn_times`, `queue`), and the same again for
  the Reader at `workbench.rs:607-622` / `views/reader.rs:100-112`.
- **Problem**: `ThreadWindow::apply(v, selected, cursor)` takes the scene's view of a
  window, then `sync` pokes six more public fields one by one with a hand-written
  `if t.x != x { t.x = x; changed = true }` each. Run 4 added three of the six.
  `queue.paragraphs(id).to_vec()` and `l.turn_times(id)` run for every window on every
  derive.
- **Why**: adding a seventh is copy-paste; forgetting the `changed = true` is a stale-paint
  bug with no test.
- **Refactor**: `#[derive(PartialEq)] struct WinProps { win, selected, cursor, anchored,
  stack_back, closed, status, composer_ui, turn_times, queue, has_input }` built once per
  window; `apply(props) -> bool` is `if self.props != props { self.props = props; true }`.
  After C2, `nodes` disappears and `turn_times` becomes a field on the item.
- **Effort**: M. **BP**: yes. **Status**: CONFIRMED.

### I3. The same fact is stored in two or three places

All CONFIRMED by reading both sides.

| Fact | Copies | Fix |
|---|---|---|
| Fork heads | `Model.fork_heads` and `UiState.fork_heads`, copied before every derive (`workbench.rs:570`, `:693`) | delete the `UiState` field; `derive` reads `model.fork_heads` |
| How long a turn took | `Live.turns[node].ms` and `UiState.turn_ms[node]`, both written at `live.rs:222-229` | keep one map (`UiState.turns: HashMap<NodeId, Turn>`) |
| Inbox count | `derive.rs:114` sets `scene.inbox`, `workbench.rs:698` sets it again to the same value | delete the second |
| Composer popover state | `Workbench.controls`, cloned into `ReaderView.controls` on every change (`workbench.rs:1391-1397`, `:607`, `:618`) and projected into each window as `composer_ui` | the Reader borrows it at render through the workbench, or gets it in its props |
| Message cursor | `Model.selected` → `Derived.cursor` → `Workbench.cursor` → `ThreadWindow.cursor` / `ReaderView.cursor` | acceptable as a pipeline, but `Workbench.cursor` is also *written* in fixture mode, so it has two owners; see I15 |
| "Is a turn running in this window" | `TabStatus::live()` (derive), `Workbench::running_reply` (`workbench.rs:283`), the ticker's own scan (`live.rs:424`), the composer's `busy` (`window.rs:1024`) | derive it once: `Win.running: Option<NodeId>` |
| Model picker label | `Controls.model/effort: HashMap<WinId, usize>` (labels only, nothing is sent) next to the real global `model` setting | fine for now; say so in the picker (it already says "label only" in code, not on screen) |

The per-feature maps are also keyed six different ways: by thread head (`parked`,
`context_tokens`), by reply node (`turn_ms`, `turns`, `plan_hidden`), by
`(node, tool index)` (`open_attachments`, `tools_open`), by tool-use id string (`tool_ms`,
`tool_started`), by `WinId` (`drafts`, `queue`, `Controls.model`), by `Vec` index
(`pinned_files`). A tool is `(node, index)` in two maps and `ToolCall.id` in two others.
Pick `ToolCall.id` for tools. None of these maps is ever pruned (session-lifetime growth;
minor).

- **Effort**: S each row. **BP**: yes.

### I4. `Live::turn_times` is quadratic and runs per window per derive

- **Where**: `views/live.rs:228-252`, called from `workbench.rs:890` (inside the per-window
  loop of `sync`) and `:608`.
- **Problem**: for each window it walks *every* entry of `node_of_item` (all windows), and
  for each entry scans `model.nodes` linearly to ask `was_cancelled`. That is
  windows × items × nodes on every derive, i.e. on every streamed frame.
- **Refactor**: `derive::thread_win` already has the node and its items in hand: emit the
  turn time there (a field on the reply's last item, or `Item::TurnTime`). `turn_times()`
  and the `TurnTime` side channel go away.
- **Effort**: S-M (easier after C2). **BP**: yes.
- **Status**: CONFIRMED (complexity by reading); cost PLAUSIBLE (small projects hide it).

### I5. The Reader is a second copy of the canvas's composer and message code

- **Where** (CONFIRMED side by side):
  - popover open/close + focus hand-back: `views/reader.rs:258-272` (`ui`) is
    `views/workbench.rs:1375-1398` (`ui_action`) minus two lines;
  - `open_menu`: `reader.rs:281-291` vs `workbench.rs:1333-1342`;
  - `composer_hit`: `reader.rs:293-308` vs `workbench.rs:1310-1330`;
  - popover keys: `reader.rs:310-325` vs `workbench.rs:1402-1414`;
  - the user bubble is hand-built in `reader.rs:440-462` while the canvas calls
    `ui::bubble_with`;
  - option role → `ButtonKind`: `reader.rs:498-502` vs `window.rs:836-840`;
  - the cursor marker `div`: `reader.rs:540-549` vs `window.rs:892-904`.
- **What is already shared** (keep): `window::tool_view`, `perm_preview`, `copy_button`,
  `turn_time`, `full_composer`. They live in `views/window.rs` although the Reader uses
  them too.
- **Why**: every composer feature of run 4 (stop square, queue tray, model picker) had to
  be handled twice, and `ComposerHit::QueueEdit/QueueClear/Stop` is now special-cased in
  three functions.
- **Refactor**: (1) move the shared drawing fns to `views/items.rs` (pure move);
  (2) one `fn popover_action(controls, input_focused, a) -> FocusMove` used by both views;
  (3) `ReaderView` in fixture mode only exists for `--fixture reading-*`: if fixtures stay,
  let the fixture Reader own a `Controls` and call the same helper; (4) one
  `fn message_content(item, style: Canvas | Reader)` for bubble, reply, permission card.
- **Effort**: 1 = S, 2 = S, 4 = M. **BP**: yes.

### I6. Two diff bodies, four diff components, and a flatten-then-re-pair round trip

- **Where**: `scene.rs:178-190` (`Body::Diff { before, after }` and `Body::Unified { path,
  rows, banner }`), `derive.rs:696-710` (`unified`), `clerse-theme/src/components/content.rs:737`
  (`diff_block`), `:743` (`diff_block_rows`), `:758` (`diff_preview`), `:886` (`diff_split`
  + `pair_rows`), `views/window.rs:1095-1116`.
- **Problem**: commit `be98666` added `Body::Unified` as a real unified diff; commit
  `1283023` then made it draw side by side. So today `derive` takes `(old, new)`, flattens
  them into one list "removed rows then added rows", and the theme's `pair_rows` splits that
  list back into left/right pairs. The variant is still called `Unified`, and its doc comment
  says "drawn side by side". `Body::Diff` (fixtures) is the same data without the detour.
  The scene→theme `DiffKind` mapping is written three times (`window.rs:278-282`,
  `window.rs:613-617`, `reader.rs:783-787`). Inside the theme (sub-audit) the three
  renderers repeat their parts: the `DiffKind → (bg, colour)` match (`content.rs:664-668`,
  `:859-863`), `.replace(' ', "\u{a0}")` (`:684`, `:877`), the row height `u(20.)` four
  times, the gutter triple `(8., 18., 10.)` three times. `reader.rs:819-861` (`side_body`)
  has copy-paste `Body::Diff` and `Body::Unified` arms. `pair_rows` is tested for one
  shape only (no context lines, no removed-after-added run).
- **Refactor**: one `Body::Diff { path: Option<String>, banner: Option<String>, before,
  after }`; `derive` fills `before`/`after` directly (delete `unified` for windows; the
  permission-card preview keeps its flat list). Keep both looks if you want them, as a
  style flag on one theme function. One `fn diff_lines` (it exists at `window.rs:610`);
  `perm_preview` calls it.
- **Effort**: M. **BP**: yes if both looks are kept; otherwise fixtures change look (your call).
- **Status**: CONFIRMED.

### I7. `derive.rs`: tool names as strings in eight places; `tool_group` parses its own output

- **Where**: `"Edit" | "Write" | "MultiEdit"` at `derive.rs:755`, `:768`, `:798`, `:1063`,
  `:1117`; `"Read" | "Grep" | "Glob"` at `:650`, `:797`; `"TodoWrite"` at `:510`, `:813`,
  `:815`; `"Bash"` at `:751`, `:886`, `:1064`.
  `tool_items` `class` closure returns `0 / 1 / 2` (`:796-800`).
  `tool_group` decides "is this an edit group" with
  `rows[0].verb != "Read" && rows[0].verb != "Search"` (`:951`) and counts files with
  `r.verb == "Read"` (`:969`, `:972`): it reads back the display strings `tool_row` just
  produced, although the caller knew the class one line earlier.
  `tool_row` decides "this tool waits on a card" by `r.tool_name == t.name && r.input ==
  t.input` (`:881-883`): two identical pending commands in one reply both show as waiting.
- **Refactor**: `enum ToolKind { Read, Search, Edit, Shell, Plan, Other }` with
  `fn kind(name: &str) -> ToolKind` in one place; `attach_kind`, `tab_status`, `card`,
  `stat`, `tool_items` match on it. Pass the kind into `tool_group`. Renaming a verb then
  cannot break grouping. For `waits`: the protocol has no `tool_use_id` on
  `PermissionRequest` (checked, `clerse-protocol/src/lib.rs:97-109`); note it for the
  protocol pass in C1 step 2.
- **Effort**: S-M. **BP**: yes. **Status**: CONFIRMED.

### I8. Pinned files (`b36b1fa`): index-keyed window ids, disk I/O in the pure module

- **Where**: `derive.rs:48-78` (`PinnedFile::read`, `pinned_win(i)`), `derive.rs:288-315`,
  `views/workbench.rs:1075-1104` (`pin_file`).
- **Problems** (all CONFIRMED by reading):
  1. `pinned_win(i)` is the position in `UiState.pinned_files`. `pin_file` un-pins with
     `retain`, so the remaining files shift down and inherit each other's window entity
     (scroll position, fade state). Index-as-identity again (C2's cousin).
  2. `derive.rs` opens with "Pure: no gpui" and contains a blocking `std::fs::File::open`.
     It is called on the UI thread from a key handler.
  3. `lines: f.lines.clone()` copies up to 200 KB per pinned file into the scene on
     **every** derive, i.e. every streamed frame.
  4. The path comes straight from a tool call's `file_path` (Claude's choice) and is read
     by the UI process, not through the daemon. That is outside the guardrail's letter
     ("the UI reaches the daemon only through the socket") but inside its spirit to
     question: the UI now reads arbitrary files, with no check against the "never read
     credential files" hard rule. Low risk (the owner presses the key), worth a decision.
  5. `paths.dedup()` (`workbench.rs:1096`) only removes *adjacent* duplicates; harmless
     because of the later `any` check, but it does not do what it reads as.
- **Refactor**: key the window by a hash of the path (or a counter stored in `PinnedFile`);
  move `PinnedFile::read` to `views/live.rs`; hold lines as `Rc<[String]>` so the scene
  clone is a pointer copy; decide (4) explicitly and write it in `docs/decisions/`.
- **Effort**: S. **BP**: yes except the scroll-state fix.

### I9. Key names are strings in four lists, and views write model fields directly

- **Where**: key lists at `views/mod.rs` `bind_keys`, `state.rs:337` (`VIEW_KEYS`),
  `views/workbench.rs:423-434` (`view_key`), `workbench.rs:1806-1848` (`help_overlay`);
  string keys synthesised by the view: `"ctrl-c"` (`:1313`), `"enter"` (`:208`, `:1548`),
  `"escape"` (`:1558`), `"tab"`, `"ctrl-k"`, `"c"`, `"r"`, `"ctrl-n"` (`rail`, `:634-641`),
  `"j"`/`"k"` (`:1039`), blocked keys `"y" | "a" | "n" | "N"` (`:373`).
  Direct model writes from views: `rail` sets `l.model.menu.screen`, `.row`, `.layer` and
  calls `menu_live(0)` with a literal `0` for "now" (`:655-662`); `crumb_home` the same
  (`:677-678`); `refresh_reader` sets `l.model.view` and `l.model.status` (`:574-575`);
  `copy_message` sets `l.model.status` (`:1264`); the path-input subscription writes
  `l.model.path_input` (`:206`).
- **Problem**: a button is implemented as "press these keys, then patch the model so it
  lands on the right screen". The model's own `perform(Action)` exists (`state.rs:970`) but
  the views go around it. A typo in a key string compiles and does nothing.
- **Refactor**: the views call `model.perform(Action::OpenInbox)` etc.; `Model::key` maps a
  key name to an `Action` in one table; the help sheet is generated from that table.
  Start with the three rail buttons (S), then the rest.
- **Effort**: M overall, in S steps. **BP**: yes. **Status**: CONFIRMED.

### I10. Enums flattened to strings between layers

- `Composer::Full.mode: String` (`scene.rs:369`): `derive.rs:600-606` turns `Mode` into
  `"normal" / "insert" / "request" / "add-project"`, the theme compares
  `st.mode.as_ref() == "insert"` (`clerse-theme/src/components/composer.rs:360`).
- `PermOption.key: String`: `window.rs:291-299` (`decision_key`) detects "this is a
  permission card, not a question" with `p.options.iter().any(|o| o.key == "y")`, and
  `select.rs:169-177` (`option_role`) picks the button style with
  `matches!(o.key.as_str(), "n" | "d")`. `WinEvent::Decide(WinId, usize, &'static str)`.
- `plan_steps` maps `"completed"` / `"in_progress"` (fine: that is Claude's JSON, parsed
  once at the edge. Keep).
- **Refactor**: `Composer::Full.mode: ComposerMode` (a scene enum; the theme takes its own
  small enum or a `(letter, typing: bool)` pair); `PermissionCard.kind: Decision | Question`
  and `PermOption.decision: Option<Decision>` using `clerse_protocol::Decision`.
- **Effort**: S each. **BP**: yes. **Status**: CONFIRMED.

### I11. Tests: run-4 logic is covered only through gpui, and the daemon's strings are copied into the tests (sub-audit)

- **Missing direct tests** (CONFIRMED by grep; `derive.rs` has no `mod tests`, everything
  goes through `derive()` in `tests/derive_scene.rs`):
  - `Workbench::pin_file` (`workbench.rs:1075-1104`): no test mentions `PinFile` or
    `shift-p`. It has a pin-next / unpin-all branch and a real disk read.
  - `tool_row`: `ToolState::Waiting` (`derive.rs:913`) is never asserted anywhere.
  - `tool_group`: the "Editing" (`:961`) and "Searching" (`:973`) leads are untested.
  - `reason`: the 40-character cut (`:936`), the one branch that slices by char index.
  - `edit_pair`: no test mentions `MultiEdit`.
  - `tool_items`: the `plan_hidden → PlanNote` branch (`:821`) is covered only by a gpui
    test (`workbench.rs:3110`).
  - `month_day`: two dates, no Feb 29 / Dec 31.
  - `Model::submit_to` (`state.rs:1087`) offline branch and `Model::new_root_chat`
    (`state.rs:1289`) no-project branch: only reached through gpui tests, those branches not
    at all.
  - Well covered: `tab_status`, `relative_time`, all of `ui_state.rs`, `views/queue.rs`,
    `views/camera.rs`.
- **Daemon literals in tests**: `"cancelled"` / `"denied"` are hard-coded in
  `derive_scene.rs:610, 725, 861, 938`, `state.rs:2341`, `workbench.rs:2670`,
  `views/live.rs:617`. If the daemon's wording changes, the UI breaks and every test stays
  green. `fixtures/tapes/deny.ndjson:19` carries the real string and no test asserts on it.
  → one `play_tape("deny.ndjson")` test that expects `stat == "rejected"` (plus C1's
  shared constants).
- **Real sleeps**: `std::thread::sleep(MODAL_GRACE_MS + 50)` three times
  (`workbench.rs:2914`, `:3272`, `:3490`), ~2 s of wall time. `set_guard_clock` (`:3176`)
  already does the same without sleeping, and is re-implemented inline at `:2953` and
  `:3536`. → use it in all five places. These tests also rely on `Instant::elapsed()` of a
  future instant returning 0, which std allows to panic; C4's `frozen_ms` pattern on
  `Live::now_ms` removes that.
- **Keep**: `fifty_deltas_between_frames_cost_one_derive` / `fifty_deltas_cost_one_reader_derive`
  (`:3408`, `:3510`). One derive per frame is a designed property and `derives` is a
  production stats field. Only their content check
  (`format!("{:?}", ..).contains("w49")`) is brittle: match on the item instead.
  `two_hundred_nodes_twenty_forks_derive_fast` (`derive_scene.rs:819`, wall clock < 50 ms):
  0 failures in 120 loaded runs; leave it.
- **Pinned to the fixture's pixels**: the point `(355, 700)` "bare canvas left of the main
  window" appears four times (`:2248`, `:2327`, `:2368`, `:2496`), `(930, 955)` "on the
  bar" once; `derive_scene.rs:155` pins `rect.h == 773.`. → derive the points from
  `chrome::canvas_rect` and `drawn_rects`.
- **Vacuous negative**: `workbench.rs:2987` checks that `"copy-1-1"` is *not* drawn with a
  hard-coded id while the positive case computes `(win, item)`; it passes for the wrong
  reason if indices shift. (gpui never clears `debug_bounds`, so `is_none()` only ever
  proves "never drawn".)
- **Duplicated builders**: `fn node(..)` five times (`derive_scene.rs:16`, `state.rs:1486`,
  `workbench.rs:2743`, `reader.rs:904`, `menu_live/tests.rs:17`), `tool` three times,
  `live_model` twice, `project` twice. → one `#[cfg(test)] pub mod testkit`.
- **Over-long tests**: `derive_scene.rs:207` (105 lines: rows, states, attachments, diff
  windows), `workbench.rs:3006` (104 lines: unfold, open, minimise, restore). Split at
  their section comments.
- **Effort**: S each except the testkit and the splits (M). **BP**: yes (tests only).

### I12. `derive` does the whole project every streamed frame, with deep clones

- **Where**: `derive.rs:105-378` (`derive`, 273 lines), `:495-638` (`thread_win`, 143
  lines), `:1136-1158` (`parsed`), `views/window.rs:424-433`, `reader.rs:592-600`.
- **Problem**:
  - `parsed` caches the markdown parse per node, then returns `e.1.clone()`: a deep copy of
    every message's blocks in every thread on every derive.
  - `ThreadWindow::apply` compares the whole `Win` (`*self.win != *v.win`) and clones it
    again into an `Rc` when it differs: the streaming window's full item list is copied
    once per frame.
  - `from_item` lookups (`derive.rs:260-265`, `:327-332`, `:356-361`) scan the whole
    `node_of_item` map per link.
  - The Reader derives the *canvas* scene with every attachment of the project opened
    (`reader.rs:592-600`, its own `ponytail:` note) and throws most of it away.
    `reader_scene` is 221 lines (sub-audit): it clones `UiState`, runs the full `derive`,
    then does a linear `windows.iter().find` per tool (`:647-651`), mixes in mockup pixels
    (`:738-788`; `y: 132.0` duplicates `THREAD_TOP`), and re-parses derive's own output
    with `l.starts_with("$ ")` (`:868`). → split into `side_items()` / `thread_pane()`,
    open only this thread's tools.
  - `derive` is not pure in the strict sense: `parsed` is a thread-local cache. Harmless
    (keyed by text), but the module doc says "Pure".
- **Refactor** (measure with `CLERSE_FRAME_STATS` before each): `Vec<Block>` →
  `Rc<[Block]>` in `Item` (clone and compare become pointer operations for unchanged
  messages); split `derive` into `place_threads` / `build_windows` / `link_windows`
  (pure moves, each under 80 lines); after C2 the `from_item` scans become a field read.
- **Effort**: `Rc` = M (touches fixtures), split = S. **BP**: yes.
- **Status**: code CONFIRMED; cost PLAUSIBLE (the only number in the tree is the comment
  "40 messages cost ~8 ms a derive" without the cache).

### I13. Debug selectors and test hooks in production code

- **Where**: `debug_selector` outside test modules: 6 in `views/window.rs` (`:143`, `:162`,
  `:242`, `:260`, `:717`, `:846`), 1 in `views/reader.rs`, 5 under `views/menu/`.
  `Live.outbox` and the `send_all` branch are `#[cfg(test)]` (fine). `Workbench` has 12
  `pub` fields, several of them public only so tests can poke them (`hidden`, `cursor`,
  `controls`, `windows`, `reader`, `menu_view`).
- **Problem**: gpui compiles `debug_selector` to a no-op outside test builds, so this is
  not a runtime cost; the cost is reading. `tool_view` (147 lines, five closures) spends a
  fifth of its length building selector strings and ids, and `spin` hashes `(key, n)` with
  `DefaultHasher` to make an element id (`window.rs:185-190`) where gpui's
  `ElementId::NamedInteger(name, n)` does it natively.
- **Refactor**: one helper `fn clickable(el, id: String, on_click)` that sets `.id`,
  `.debug_selector`, cursor and hover together (the four copies in `tool_view` collapse);
  replace `spin`. Make the test-only `pub` fields `pub(crate)`.
- **Used or not** (sub-audit): every selector family is used by at least one test
  (`composer-*`, `queue-*`, `popover-row-*`, `plan-dismiss`, `plan-note`, `bar-*`,
  `minimap-hide`, `copy-*`, `reader-copy-*`, `tool-*`, `tools-*`, `tool-min-*`,
  `tools-folded-*`, `decide-*`, `menu-*`, `ws-row-*`, `filter-chip-*`,
  `reader-accent-tab`). Only `bar-ZoomIn`, `bar-ZoomOut`, `bar-Focus`, `bar-Section` are
  never looked up, and those come out of one `format!` in `frame.rs:356`. So: nothing to
  delete, only to consolidate.
- **Effort**: S. **BP**: yes.
- **Status**: CONFIRMED.

### I14. Names that point at the wrong file

- `UiState` lives in `derive.rs:20`; `ui_state.rs` holds `Controls` (the composer
  popovers). Anyone looking for "UI state" opens the wrong file. → move `UiState` and
  `PinnedFile` to `ui_state.rs`; rename today's content to `composer_controls.rs`.
- `views/window.rs` holds the drawing shared with the Reader (I5) → `views/items.rs`.
- `derive.rs` is five things: thread building (`threads`, `thread_win`), tool rows
  (`tool_items`…`stat`), attachment windows, the permission card, and text formatting
  (`title_of`, `slug`, `format_tokens`, `format_duration`, `relative_time`, `month_day`).
  → `derive/{mod,threads,tools,format}.rs`, pure moves.
- `Body::Unified` is drawn split (I6).
- "thread" (622 identifier/comment hits) vs "chat" (47): the code says thread, the newest
  UI strings say chat: the bar button is "New chat" (`clerse-theme/.../frame.rs:469`)
  while the window it creates is titled "New thread" (`derive.rs:589`,
  `menu_live.rs:241`) in a section labelled "Main thread" (`layout.rs:159`). Pick one word
  for the screen (the owner's recent previews say "chat"); keep `thread` in code if you
  like, but then `new_root_chat` (`state.rs:1289`) is the odd one out.
- **Effort**: S each, pure moves/renames. **BP**: yes except the visible label.
- **Status**: CONFIRMED.

### I15. Fixture mode lives inside the production views

- **Where**: `Source::Fixture { saved }` (`workbench.rs:61-67`), `Workbench.hidden`
  ("fixture mode" per its own doc, `:94`), `cursor_shown`, `select::select_window`,
  `select::message_order`, the fixture half of `toggle_attachment_at` (`:1133-1154`),
  `toggle` (`:1181-1186`), `click_window` (`:1005-1011`), `move_cursor` (`:1042-1057`);
  `ReaderView` fixture paths (10 `on_event` checks).
- **Problem**: the mockup viewer and the real app share one struct, so each handler has two
  bodies and several fields mean something in one mode only. The fixtures are still how
  the gpui tests and screenshots work, so this is not dead code.
- **Refactor (cheap version)**: keep fixtures, but feed them through the *same* path as
  live: a fixture becomes a `Scene` plus a tiny `FixtureSource` that implements the three
  things the workbench asks of `Live` (select a window, toggle an attachment, toggle a
  flag). The handler bodies then have one branch. Do this only after C3 steps 1-3, when the
  file is small enough to see it.
- **Effort**: M. **BP**: yes. **Status**: CONFIRMED (branch count), judgement call.

### I16. `home_win` patches the derived scene from the view, every frame

- **Where**: `views/workbench.rs:768-788`, called from `follow` (`:720`, every
  `canvas_frame`) and `zoom_step` (`:1451`); added by `0415501`.
- **Problem**: the empty project's window size depends on the canvas size, which `derive`
  does not know, so the view reaches into `self.scene.windows` and the "Main thread"
  section and resizes them after the fact ("Idempotent", says the comment). The `Scene`
  the views draw is therefore not the `Scene` `derive` returned, and `derive_scene.rs`
  tests cannot see it.
- **Refactor**: pass the canvas size into `derive` through `UiState` (one `Option<(f32,
  f32)>`), mark dirty on resize while the project is empty, and let `layout::workbench`
  size the home window.
- **Effort**: S. **BP**: yes. **Status**: CONFIRMED.

### I17. `state.rs` still carries the card-canvas model nobody draws (sub-audit, spot-checked)

- **Where**: `state.rs:21-28` (`COL_W`, `ROW_H`, `CARD_W`, `CARD_H`, `PAN_STEP`),
  `:194-274` (`state::Rect`, `layout()`, `fork_indent()`, `follow()`), `:167`
  (`list_offset()`), `:413` (`has_children()`), `:433` (`branch_label()`), `:1229`
  (`Model::paste()`), fields `Model.depth`, `.camera`, `.zoom`, `.follow_pending`
  (`:281`, `:299-303`), and the pan/zoom arms of `key_normal` (`:1029-1040`).
- **Problem**: none has a production caller outside `state.rs` (I re-grepped
  `fork_indent`, `list_offset`, `branch_label`, `has_children`, `paste`, `COL_W`, `CARD_W`,
  `follow_pending`: zero hits elsewhere). Some are kept alive only by `state.rs`'s own
  tests; the camera fields are written and never read; the pan/zoom keys are bound to
  canvas actions in `views/mod.rs`, so those `key_normal` arms never run.
- **Why**: ~150 lines plus their tests describe a UI that was replaced (ADR 0004). A
  reader of `Model` learns that the model owns a camera and a card layout. The real owners
  are `Workbench.camera` and `layout.rs`.
- **Refactor**: delete the items and the tests that only exercise them. Keep
  `expand_tilde`, `ModalGuard`, `questions`, `is_question`, `model_label`. This removes
  tests, so it needs your explicit OK under "never loosen a check": they test dead code,
  not behaviour.
- **Effort**: S. **BP**: yes.

### I18. Dev-only code is compiled into the shipped binary (sub-audit, spot-checked)

- **Fixtures**: `fixtures.rs` (1,536), `menu_fixtures.rs` (1,583), `reader_fixtures.rs`
  (754) are unconditional `pub mod`s (`lib.rs:6-13`). Runtime users: `main.rs:39-62`
  (`--fixture`, used by `scripts/shot.sh`) and the menu backdrops at
  `views/menu/mod.rs:77-79, 288`. No live path references them. They drag along
  `views/menu/organize.rs` (224 lines; `menu_live` never builds `Main::Organize` or
  `Side::Move`), `MenuView.canvas`, and three `SheetUi` fields.
- **Gallery**: `clerse-theme/src/gallery.rs` (1,044 lines) ships through
  `--fixture gallery` (`main.rs:125`). Its header says "every component in every state",
  yet it shows none of the run-4 components (`plan_card`, `plan_note`, `tool_dash`,
  `tool_folded`, `quiet_row`, `diff_split`, `diff_preview`, `diff_path`, `diff_banner`,
  the queue tray, the two-column popover, the Viewer frame).
- **Two versions of the menu parts**: 14 public builders in `components/menu.rs` have no
  caller in `clerse-ui`, only in the gallery: `side_row`, `sidebar_header`, `group_header`,
  `table_header`, `table_row`, `thread_row`, `daemon_footer`, `selection_bar`,
  `pickup_card`, `minimap_header`, `connector`, `kbd_icon`, `seg_text`, `countdown_bar`
  (I re-grepped six: zero hits in `clerse-ui`). The app draws newer copies in
  `components/menu_shell.rs` (`menu_side_row`, `ws_table_row`, …). So the gallery shows the
  version the app does not draw.
- **Example-only painters**: `shapes.rs:491, 528` `paint_folded`, `paint_tab_stack` (the
  crate's only two `#[allow(clippy::too_many_arguments)]`) are called only from
  `examples/shapes.rs`.
- **Refactor**: (1) delete the 14 old builders and point the gallery at the live ones;
  (2) add the run-4 components to the gallery or stop calling it complete; (3) a cargo
  feature `fixtures` gating the three fixture modules, the `--fixture` branch, the gallery
  and `organize.rs` (`#[cfg(any(test, feature = "fixtures"))]`); `shot.sh` passes
  `--features fixtures`.
- **Effort**: 1 = M, 2 = M, 3 = M. **BP**: yes for the app.

### I19. The menu clones the whole workspace on every frame and key (sub-audit)

- **Where**: `state.rs:933` (`Model::menu_live`), called at `workbench.rs:1758` (every
  workbench render while the menu shows) and `state.rs:953, 962` (every menu key and
  click); `views/menu/mod.rs:99`.
- **Problem**: each call clones `projects`, every project's `Vec<Node>`, `fork_heads` and
  `permissions`, builds a full `MenuScene`, and deep-compares it with the last one. One key
  builds the context twice (`menu_live.rs:2104, 2109`). Its own `ponytail:` note
  (`state.rs:930`) admits the copy. Combined with I1 this runs at frame rate while a turn
  streams behind the menu.
- **Refactor**: `Live<'a>` that borrows `&[Project]`, the node map and the current
  project's `&[Node]`; or keep the current project's nodes in the same map as the others
  (which also removes the `nodes`/`menu_nodes` and `fork_heads`/`menu_forks` split).
- **Effort**: M. **BP**: yes.

### I20. The theme hard-codes the UI's effort list length (sub-audit, spot-checked)

- **Where**: `clerse-theme/src/components/composer.rs:373`:
  `p = p.columns(rows.len() - 5).width(186.)`.
- **Problem**: `5` is `EFFORTS.len()` from `clerse-ui/src/ui_state.rs:15`. Add or remove an
  effort level and the picker splits its columns in the wrong place with no error; with
  fewer than five rows the subtraction underflows a `usize` and panics in a debug build.
- **Refactor**: the UI passes the split: `Composer::menu(at, rows, cursor, left:
  Option<usize>)` with `ui_state::LEFT`.
- **Effort**: S. **BP**: yes.

### I21. Setting names, scopes and error codes are strings spelled in many places (sub-audit)

- **Where**: `"project:{id}"` formatted and parsed at `state.rs:539, 556, 670, 702, 717`;
  `"global"`, `"model"`, `"permission_timeout_secs"` as literals in
  `state.rs:464, 696, 732-733`, `menu_live.rs:2170-2171, 2273-2274`,
  `menu_live/ui.rs:346-347`, and again as `MENU_SETTINGS[0]` (`state.rs:470, 725, 924`);
  `e.code == "not_found"` (`state.rs:576`); `TIMEOUT_DEFAULT` / `TIMEOUT_MAX`
  (`menu_live.rs:37-38`) copy numbers from the daemon's `permissions.rs`.
  `Model::on_response` (174 lines, `state.rs:567`) tells five `SettingsGet` arms apart by
  string guards, so arm order matters.
- **Why**: a typo compiles and silently drops a response. `clerse-protocol` has no typed
  alternative today (checked).
- **Refactor**: constants and a `project_scope(id)` helper in `clerse-protocol` (constants
  only, no wire change, but it is the protocol crate: your review); two named constants
  instead of `MENU_SETTINGS[i]`; `fn on_setting(scope, key, value)` and
  `fn on_node_list(..)` pulled out of `on_response`.
- **Effort**: S-M. **BP**: yes.

### I22. 31 theme colours live outside `tokens.rs`, unguarded (sub-audit, spot-checked)

- **Where**: 31 `const X: u32 = 0x…` outside `tokens.rs` by my grep (the sub-audit counted
  33 including two other forms): all of `menu_files.rs`, `menu_columns.rs`,
  `menu_settings.rs`, plus `menu_palette.rs:8-16`, `menu_shell.rs:9, 268, 270`,
  `menu_organize.rs:46`; one inline `color_a(0x00000080)` at `menu_palette.rs:79`.
- **Problem**: `clerse-ui/tests/no_colour_literals.rs` scans `clerse-ui/src` only, so the
  rule in `clerse-theme/src/lib.rs:3` is not enforced in the crate it is about. Many
  values exist under several names: `0xF7EEEA` ×4 (`CURSOR_TEXT`, `ON_ACCENT_LABEL`,
  `MODE_INSERT_TEXT`, `PILL_LIVE_TEXT`), `0x2C2B2A` ×4, `0x222120` ×4, `0x3A3836` ×3,
  `0x33312F` ×3, and `VIEWER == ACCENT` (`0x8A4A3B`). `hover_fill` (`popover.rs:188`)
  matches on colour *values*, so aliases behave alike by accident.
- **Refactor**: move them into `tokens.rs`; alias true duplicates
  (`pub const VIEWER: u32 = ACCENT;`); add the same scan test to the theme crate, exempting
  `tokens.rs`. Separate names for the same value are fine when the *roles* differ; decide
  per group.
- **Effort**: M. **BP**: yes.

### I23. Theme components steered by bool flags and by parsing their own text (sub-audit, spot-checked)

- `FolderTab` (`components/window.rs:31-45`) has eight bools (`selected`, `plain`,
  `two_sided`, `reader`, `strong`, `back`, `waiting`, `viewer`; I read the struct) resolved
  by `if` order inside the paint closure (`:123-168`); `WindowFrame` adds `viewer`,
  `big_controls`, `show_controls` and `tab_pads: Option<(f32, f32, f32)>`. Illegal
  combinations compile. → `enum TabLook { Selected, Window, Plain, StackFront, StackBack,
  Viewer }` plus `waiting` and `two_sided`.
- `tool_row` (`components/content.rs:341`): besides the `[&str; 3]` argument, it splits
  `text[2]` on whitespace and colours each word by its first character (`+` green, `−`
  red; `:400-405`). The UI built that string from two numbers one call earlier. →
  `struct ToolLine { lead, rest, added: Option<u32>, removed: Option<u32>, time }`.
- `quiet_row(mark: Option<Icon>)` uses "has an icon" to mean "failed".
- **Effort**: M / M / S. **BP**: yes.

### I24. Three text editors; the draft lives in two places (sub-audit)

- **Where**: `state.rs:50-115` (`Input::edit`, `prev_boundary`, `next_boundary`,
  `insert`), `views/input.rs` (`TextInput`, the one that is on screen),
  `menu_live.rs:2139-2207` (`edit_key`, a third one with `text.pop()`).
- **Problem**: `Workbench::on_key` returns early while an input has focus
  (`workbench.rs:1569-1574`), so `Model`'s own editor is close to unreachable; the text is
  shuttled between `Model.prompt` / `Model.path_input` and `TextInput.content`
  (`workbench.rs:206, 448-449, 461`). `edit_key`'s `"space"` arm cannot be hit because
  `live::key_name` emits `" "` (`live.rs:462`).
- **Refactor**: reduce `state::Input` to a `String`; delete `edit`, `paste`, `cursor`.
- **Effort**: S. **BP**: yes, apart from typing into an unfocused add-project field.
- **Status**: duplication CONFIRMED; reachability PLAUSIBLE.

### I25. Menu state is typed by index where enums exist (sub-audit)

- **Where**: `MenuState.col: usize` (0/1/2), `folder: usize` (`menu_live.rs:107-109`);
  `MenuUi.sort: (usize, bool)` with magic `0`, `2`, `5`; `filters: [usize; 4]` matched
  against the order of a label array (`menu_live/ui.rs:48, 56, 176-204`); `Click::View(usize)`
  although `ViewMode` exists (`views/menu/shell.rs:59-61` converts enum → index → enum);
  `Click::Nav(usize)` ("0 Home, 1 Waiting, 2.. workspaces").
- **Problem beyond readability**: `Click::Nav(n)` and `Click::Row { i }` are resolved
  against *fresh* data (`ui.rs:366, 387`), not the frame that was drawn. An event between
  paint and click selects the neighbouring row. Same family as C2.
- **Refactor**: `enum Col`, `Folder`, `SortCol`, `StatusFilter`; clicks carry `ProjectId` /
  `NodeId`.
- **Effort**: M. **BP**: yes (and it closes the race).
- **Status**: types CONFIRMED; the race PLAUSIBLE (one-frame window, not reproduced).

---

## Minor

All CONFIRMED by reading unless marked.

| # | Where | Problem | Fix | Effort | BP |
|---|---|---|---|---|---|
| M1 | `derive.rs:495-501` `thread_win(.., rect)` | all four callers pass `ZERO` (`:189`, `:194`, `:208`, `:214`) | drop the parameter | S | yes |
| M2 | `workbench.rs:698` | `scene.inbox` set to the value `derive` already set | delete the line | S | yes |
| M3 | `workbench.rs:745-748` | re-implements `target_camera()` (`:797-802`) inline | call it | S | yes |
| M4 | `derive.rs:1153` | `\|\| e.1.is_empty() && !text.is_empty()` can only be true for whitespace-only text (a fresh entry has `e.0 == ""`, so `e.0 != text` already covers it) | delete the clause | S | yes |
| M5 | `views/queue.rs:36-46` `Queue::remove` | no caller outside its own test (grepped) | delete with its test | S | yes |
| M6 | `workbench.rs:1211-1250` `tool_click` | two early returns, then a `match` whose last arm lists the variants already handled so it compiles | one `match c { .. }` over all five variants | S | yes |
| M7 | `views/window.rs:762-763` | doc says "keyed by index" but the code keys by `ItemKey` since `3a612e9` | fix the comment | S | yes |
| M8 | `workbench.rs:1173`, `:1232`, `:1245`, `reader.rs:251` | `if !set.remove(&k) { set.insert(k); }` four times | `fn flip<T: Ord>(set, k)` | S | yes |
| M9 | `window.rs:278-282`, `:613-617`, `reader.rs:783-787` | scene `DiffKind` → theme `DiffKind` three times; same shape for `ToolState→ToolMark`, `PlanState→PlanMark`, `Dot→DotState`, `Menu→ComposerMenu`, `ComposerHit→Hit` | one `From` impl each in `views/items.rs` (the mirror enums are the price of a gpui-free `scene`; keep them, write each mapping once) | S | yes |
| M10 | `derive.rs:295-314`, `:616-637`, `:1042-1058`, `fixtures.rs` ×5 | the 15-field `Win { .. }` literal written eight times | `Win::new(id, kind, title, rect, body)` + struct update | S | yes |
| M11 | `workbench.rs` ×6 (`point(pan.0, pan.1)`) | the camera is `Camera { pan: Point, zoom }` in `canvas.rs` and `((f32, f32), f32)` in `camera.rs`/`fit.rs` | one type; `Glide` and `Follow` take and return `Camera` | S | yes |
| M12 | `derive.rs:384-420` `branch_height` | `22.`, `30.`, `170.`, `20.`, `27.`, `144.`, `56.` restate the theme's rendered heights by hand (its `ponytail:` note says "estimate") and will drift when a row style changes | name them next to the theme tokens they mirror (`TOOL_ROW_H`…), or export the heights from the theme | S | yes |
| M13 | `views/window.rs` (18 `u(<literal>)`), `views/reader.rs` (67) | px literals with a mockup reference in a comment at best; `no_colour_literals.rs` guards colours only | leave the one-offs; promote the ones repeated across both files (gutter 11, cursor marker −11/3/3/2, list padding 20/18/17/4) to tokens | S | yes |
| M14 | `derive.rs:103` `CONTEXT_MAX = 200_000.` | the context meter assumes one model's window | read it from the model setting when the picker becomes real; note only | - | - |
| M15 | `workbench.rs:1535-1543`, `:1513-1531`, `:1659` | every pointer move over bare canvas allocates `drawn_rects` and notifies the workbench; `canvas_frame` computes `drawn_rects` again | cache `drawn_rects` when the scene changes (PLAUSIBLE cost) | S | yes |
| M16 | `views/window.rs:694` `turn_time` | reads the wall clock (`unix_ms()`) inside a draw function to decide whether to animate | pass `now` in, or decide in derive | S | yes |
| M17 | `workbench.rs:1199` | `WinEvent::Focus(_)` ignores which window was clicked (works only because the mouse-down selected it first) | pass the id to `toggle` like `Park` does | S | yes |
| M18 | `views/queue.rs:50-65` `ended` | returns `Vec<(WinId, NodeId, String, bool)>`; the caller destructures four positional values | a small `struct Ended` | S | yes |
| M19 | `workbench.rs:337` | held text joins paragraphs with `replace("\n\n", " ")` because the input is one line (its `ponytail:` note) | fine until the multi-line box; note only | - | - |
| M20 | `ui_state.rs:17-21`, `:105-146` | the two-column model picker is one flat list; `cursor >= LEFT` arithmetic appears six times | `enum Cursor { Model(usize), EffortRow, Level(usize) }`; cheap now, the picker is 90 lines | S | yes |
| M21 | `derive.rs:1228-1238` `month_day` | hand-rolled civil-from-days to print "Nov 25" | keep (12 lines beat a date crate); make sure it has a direct test | S | yes |
| M22 | `workbench.rs:1870` | `use crate::scene::Win;` in the middle of the file, between an enum and a fn | move to the top | S | yes |

From the sub-audits (CONFIRMED by them; not re-read by me):

| # | Where | Problem | Fix | Effort | BP |
|---|---|---|---|---|---|
| M23 | theme `components/window.rs:198, 673, 736, 898, 957` | `slant + 0.62 * h` five times with ad-hoc `- 7.`, `+ 8.`, `- 10.` | `fn tab_pad_right(h)` | S | yes |
| M24 | theme `composer.rs:229, 448-450`, `window.rs:936` | `u(14.)` radius although `WINDOW_RADIUS` exists; the tray's `.mx(u(-16.)).mt(u(-16.))` (`composer.rs:222`) must match `.px(u(16.)).pt(u(16.))` (`:445`) by hand | use the token; one `COMPOSER_PAD` | S | yes |
| M25 | theme `tokens.rs` `FOLLOW_SLACK` | scroll behaviour, not a look | move to `clerse-ui` | S | yes |
| M26 | theme: `clickable` (`composer.rs:128`), `clickable_tab` (`window.rs:432`), `btn` closure (`window.rs:469`), `tab_at` (`window.rs:993`), `bar_button` (`frame.rs:351`), `minimap_header_on` (`frame.rs:540`) | six copies of "clickable if a handler exists"; seven `Rc<dyn Fn>` aliases | one helper, one alias family | S-M | yes |
| M27 | theme `content.rs:244` `PermOption.muted` | never true (`columns.rs:359`, `reader.rs:502` pass `false`) | delete the field | S | yes |
| M28 | theme `composer.rs:98-100`, `mod.rs:3`, `popover.rs:3-20` | the doc for `large` sits on `side`; "`px()` appears only for 1 px hairlines" is false; an API copy in an `ignore` block addressed to "the menu agent" | fix or delete the comments | S | yes |
| M29 | theme `tokens.rs:368` `colours_match_handoff_table`; `window.rs:1039` | the first compares each const to the same literal (cannot fail usefully); the `wait_border` test branches on an env var, so one arm never runs | drop the first or point it at the hand-off file; split the second | S | tests |
| M30 | theme, ~50 sites | `SharedString::from(x.to_string())` | take `impl Into<SharedString>` | S | yes |
| M31 | `menu_live/ui.rs:17` and `ui_state.rs:13` | `MODELS` defined twice | one const | S | yes |
| M32 | `menu_live.rs:553-600` (`ask`) vs `derive.rs:750-764` (`card`) | permission title logic twice, with different edit-tool lists (`NotebookEdit` only in the menu); a third `"Edit" \| "Write" \| "MultiEdit"` at `reader.rs:640` | one `is_edit_tool(name)` (I7's `ToolKind`); decide `NotebookEdit` | S | no (one of the two changes) |
| M33 | `state.rs:1044, 1262, 1291, 1302` | `"add a project first: ctrl-n"` four times | one const | S | yes |
| M34 | `state.rs:549`, `:520`, `:524` | `load_others` prunes `menu_nodes` but not `menu_forks`; `clear()` after `mem::take` is a no-op | prune both; delete the clears | S | yes |
| M35 | `main.rs:29` (137 lines) | `--fixture` located twice; four mutable `Option`s and `.expect("checked")`; the replay socket is a predictable name in `temp_dir()` instead of under `socket_path()`'s directory | `enum Launch { Live, Canvas, Reader, Menu, Gallery }` parsed once | S | yes |
| M36 | `state.rs:158-159` `expand_tilde` | hard-codes `'/'` (guardrail: no hard-coded separators) | `Path::join` | S | yes |
| M37 | `menu_live.rs:522` `short()` | string-matches `relative_time`'s output (`"just now"`, `" ago"`) to shorten it | a `relative_time_short()` beside it | S | yes |
| M38 | `state.rs:744` `apply` (120 lines), `route.rs:72` `route` (155), `menu_live.rs:732` `screen` (108), theme `Composer::render` (187), `Popover::render` (152) | long functions not otherwise flagged | split when next touched; no dedicated commit | - | - |

---

## Unslop list for run 4 commits

Oldest first. "→ Xn" points at the finding that carries the detail.

| Commit | Feature | What to clean |
|---|---|---|
| `37e9f38` | dash folds tool lines; chip restores | theme `tool_folded` and `plan_note` are near-identical chips (one builder); `tool_view`'s five closures and four selector strings → I13; `ToolClick::Minimise/Restore` handled by early return in `tool_click` → M6; `tools_min` is one global flag for every chat of every project (by design per D5; say so in the help sheet) |
| `8d9c3e7` | stopped tag, failed line | `was_cancelled` string compare → C1; turn time kept in `Live.turns` and `UiState.turn_ms` → I3; `turn_times` scans all nodes per item to skip stopped replies → I4; theme `quiet_row(mark: Option<Icon>)` uses "has an icon" for "failed" → I23 |
| `70ac69a` | stop square | "busy" derived in the view from `TabStatus` (`window.rs:1024`) while `running_reply` recomputes it → I3; stop is the string `"ctrl-c"` → I9; theme picks `composer-stop` / `composer-send` with two parallel `if st.busy` (`composer.rs:347-356`): one `match` |
| `68f59f3` | edits fold to "Edited N files" | `class` 0/1/2 and `tool_group` reading verbs back → I7; `line_counts` re-splits every edit's strings on every derive (fold into the cached parse if it shows up in a profile) |
| `e4f47e3` | approval card shows the edit | `perm_preview` re-writes the `DiffKind` mapping → M9; `edit_strings` is a one-line wrapper over `edit_pair` (inline it); `170. + 20. * rows` in `branch_height` → M12 |
| `0887f99` | solid waiting frame | with `9aa2b35`: three unlinked pulses per waiting window, `WAIT_PULSE_MS` in the wrong file, the env-branching test → I1, M29 |
| `c48d36f` | follow within 40 px | `near_end` is pure and tested; only `FOLLOW_SLACK` sits in the theme's tokens → M25 |
| `81608f0` | drop-downs unroll | `popover.rs:56-81` `close_fade`: a hand-rolled frame loop with `Instant::now()` and keyed state beside `motion::animate` → I1; `panel_h(1) == 42.` test pins a pixel |
| `5a5a10b` | no fork icon | nothing |
| `966575c` | plan card | `"TodoWrite"` three times and two separate "latest list" scans (`derive.rs:507-511`, `:813`) → I7; `spin(0)` id → I13; `PlanState`/`PlanMark` mirror → M9; theme `plan_card` is 87 lines with a second copy of the spinner → I1; ids `key.wrapping_add(i)` can collide across cards (PLAUSIBLE) |
| `be98666` | unified diff window | superseded by `1283023` but the names stayed → I6 |
| `585734e` | review fixes for tool rows | `contains("denied")` twice → C1; `waits` by name+input equality → I7; `tool_row(size, wrench, [&str; 3], dash, mark, key)` in the theme packs three strings into an array to stay under clippy's seven arguments, then re-parses the third to colour `+`/`−` → I23 |
| `487cf17` | held sends | queue rules live in `Workbench` → C3 step 1; `Queue::remove` unused → M5; 4-tuple return → M18; `replace("\n\n", " ")` → M19 |
| `fed0f39` | queue tray | `queue: Vec<String>` cloned into every window on every sync → I2; `QueueEdit/QueueClear` special-cased in `window::hit`, `Workbench::composer_hit` and `ReaderView::composer_hit` → I5; the tray's negative margins must match the composer padding by hand → M24 |
| `9aa2b35` | pulsing waiting border | full-rate re-render while waiting → I1; `wait_border` lerps packed RGB by shifting channels by hand (`components/window.rs:204-214`): fine, but it wants a test or a `lerp_rgb` helper next to `color()` |
| `8b2604b` | folded tab on a base | `canvas.rs` `routed` scans `scene.windows` once per link end to ask "folded?" → build a `HashSet` once (minor); theme `tab_h + 14.` fallback (`window.rs:777`) beside the `FOLD_BASE` token |
| `aea65c3` | model picker + effort column | theme `rows.len() - 5` → I20; flat-list cursor arithmetic → M20; model names hard-coded twice → M31; the picker changes a label and nothing else (documented in the file header, invisible to the user) |
| `511193b` | Viewer look | `VIEWER == ACCENT` as two unrelated consts → I22; a `viewer` bool on both `FolderTab` and `WindowFrame` → I23; leaves `LINE_ATTACHMENT*`, `LineKind::Attachment` and `connector` used by the gallery only → I18 |
| `b36b1fa` | shift-p pins a file | → I8 (all five points) |
| `1283023` | side-by-side diff, failed edit | → I6; `failed_edit` / `reason` → C1; banner text hard-coded in `derive.rs:1019` |
| `9d16289` | test module moved | nothing |
| `0415501` | 90% view, bigger home chat | `home_win` patches the scene per frame → I16; `home_size` literals `140 / 860 / 200 / 900` are named only in a comment; `if live { ZOOM_HOME } else { 1. }` in `zoom_step` is one more fixture/live fork → I15 |
| `081695f` | fixture folded height | data only |
| `3a612e9` | key folds/bumps by node | the symptom fix for C2: `ItemKey` sentinel + tag in `window.rs`, a different `ItemKey` in `reader.rs`, the `nodes` side channel; stale "keyed by index" comment → M7 |
| `bc51b1a` | plan dismiss, New chat | `plan_hidden` keyed by reply node, so a newer list re-shows the card (its own `ponytail:` note); `ToolClick::Plan` means both "hide" and "show"; "New chat" vs "New thread" → I14 |

---

## Proposed refactor sequence

One concern per commit, each reviewable in one sitting. Checks after every commit:
`cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`,
`cargo fmt --check`. Nothing here weakens a test; the two steps that delete tests (9, 10)
delete tests of code that is deleted with them and are marked "ask first".

Land or park the in-flight Viewer drag work before starting: phases 3 and 6 move the same
lines.

**Phase 0: make the checks trustworthy**
1. C4: `frozen_ms` in `Workbench::now_ms`, `stream_on()` true under `cfg!(test)`.
2. I11: `set_guard_clock` instead of the three sleeps; the same frozen clock on
   `Live::now_ms`.
3. I11: direct unit tests in `derive.rs` for `tool_items`, `tool_group`, `tool_row`
   (incl. `Waiting`), `failed_edit`, `reason` (the cut), `edit_pair` (`MultiEdit`),
   `month_day`. They are pure and about to be moved. One `play_tape("deny.ndjson")` test.

**Phase 1: the bug**
4. C1 step 1: a failing test with a Bash `Permission denied` result; then shared constants
   in `clerse-protocol`, one `user_denied` helper, exact match. (Constants only, no wire
   change; it is still the protocol crate, so show it to the owner.)
5. I20: the UI passes the popover's column split (removes the `- 5` panic).

**Phase 2: deletions (mechanical; loop until green, show the final diff)**
6. M1 + M2 + M3 + M4 (four one-line deletions).
7. M5 `Queue::remove`; M27 `PermOption.muted`; M34 redundant clears.
8. M6 `tool_click` as one match; M7 + M22 + M28 comments and imports.
9. *Ask first*: I17 dead card-canvas model in `state.rs` with its tests.
10. *Ask first*: I18.1 the 14 gallery-only theme builders (gallery switches to the live
    ones) and the two example-only painters.
11. M8 `flip`; M9 mappings written once; M10 `Win::new`; M31 one `MODELS`; M33 one const.

**Phase 3: moves and names (pure moves, no logic change)**
12. `UiState` + `PinnedFile` → `ui_state.rs`; old content → `composer_controls.rs` (I14).
13. `derive.rs` → `derive/{mod,threads,tools,format}.rs` (I14).
14. Shared item drawing → `views/items.rs` (I5.1); theme diffs → `components/diff.rs` (I6).
15. `workbench.rs` camera block → `views/workbench/camera.rs` (C3.2).
16. `workbench.rs` overlays → `views/workbench/overlays.rs` (C3.3).
17. `menu_live.rs` split at its two seams (palette/settings at `:1514`, keys at `:1890`).

**Phase 4: types instead of strings (UI crates only)**
18. `ToolKind` enum in `derive/tools.rs`, used by `card`, `ask`, `reader.rs` (I7, M32).
19. `ComposerMode` through the scene to the theme (I10).
20. `PermOption.decision` / card kind (I10).
21. `ToolLine` struct for the theme's `tool_row`; `TabLook` enum for `FolderTab` (I23).
22. Setting keys and scopes as named constants; `on_setting` / `on_node_list` out of
    `on_response` (I21).
23. Menu `Col` / `Folder` / `SortCol` enums; clicks carry ids (I25).

**Phase 5: one owner per fact**
24. I3 rows, one commit each: fork heads, turn times, popover state.
25. I24: `state::Input` becomes a `String`.
26. I6: one diff body. 27. I16: canvas size into `derive`.
28. I8: pinned files keyed by path, read moved out of `derive.rs`.
29. I22: theme colours into `tokens.rs`, scan test for the theme crate.

**Phase 6: identity (hands-on, review each step)**
30. C2a: `ThreadItem { key, node, item }` added, filled by derive and fixtures, unused.
31. C2b: readers switched one by one (cursor, copy, tool click, decisions, reader folds).
32. C2c: delete `node_of_item` and friends; I4 falls out here.
33. I2: `WinProps`.

**Phase 7: testable logic out of the view**
34. C3.1 `ComposerSession` with unit tests. 35. C3.4 predicates onto `Model`.
36. I9: rail buttons through `Model::perform`, then the key table and generated help.
37. I5.2-I5.4: Reader uses the shared popover helper and message content.

**Phase 8: needs a decision or a measurement first**
38. I1: `CLERSE_FRAME_STATS` during a long turn, then the cleanups, then (a) or (b).
39. I12 `Rc<[Block]>` and I19 borrowing `menu_live`: same, measure first.
40. C1 step 2: typed outcomes on the wire (protocol type → test → `PROTOCOL.md` → owner
    review).
41. I18.3: a `fixtures` cargo feature. 42. I15: fixture mode behind one source interface.

Stop after phase 3 if time is short: the checks are trustworthy, the bug is fixed, the dead
code is gone and every big file is split along lines that later phases reuse.

## Leave alone

- The three-layer idea (`Model` → `derive` → `Scene` → views) and "derive at most once per
  frame" (`Live.dirty`). It is the reason the fixes above are local.
- `views/camera.rs` (`Follow`, `Glide`, `zoom_snap`): pure, small, tested.
- `views/queue.rs` apart from M5/M18: the right shape for a feature (pure struct + tests);
  it is the model for C3 step 1.
- `ui_state.rs` `Controls`: pure and well tested; only M20.
- The scene/theme mirror enums: they keep `scene.rs` free of gpui. Write each mapping once
  (M9), do not merge the types.
- The viewport virtualisation in `window.rs:985-1006` and the LOD body: real, measured
  optimisations with honest comments.
- `month_day`, `slug`, `title_of`: small and boring.

## `ponytail:` debt ledger (canvas side, as found)

| Where | What it defers |
|---|---|
| `derive.rs:43` | plan card dismissal is per reply, not per chat |
| `derive.rs:56` | pinned file: one blocking read, 200 KB cap, no refresh (→ I8) |
| `derive.rs:382` | branch window height is a character-count estimate (→ M12) |
| `derive.rs:1033` | a Read attachment is drawn as a terminal body |
| `derive.rs:1145` | markdown cache is cleared at 4096 entries, not an LRU |
| `workbench.rs:336` | no multi-line input (→ M19) |
| `workbench.rs:1184` | fixtures have no park state (→ I15) |
| `canvas.rs:457` | lit dots under windows are painted then covered |
| `client.rs:7` | blocking socket writes on the UI thread |
| `reader.rs:595` | the Reader derives the canvas with every attachment open (→ I12) |
| `state.rs:930` | `menu_live` copies every loaded node per call |
| `layout.rs:146`, `route.rs:69`, `:285` | routing shortcuts (columnar assumption, O(n³) per gutter) |
| `views/input.rs:7`, `state.rs:67`, `:1201`, `stats.rs:157` | char boundaries not graphemes; one-line paste; single-select questions; thread count |
| `reader.rs:815` | Reader side-item heights are estimated from row counts |
| theme `components/window.rs:413-415` | a long tab title is hard-clipped, no ellipsis (the theme's only `ponytail:`) |

## In-flight work seen during the audit (not mine)

Dragging and minimising Viewer windows: uncommitted in the working tree when I looked
(06:36), and partly committed by another session before this report was finished. Worth reviewing
against this audit before it is committed, because it adds one more of several things
listed above:

- `UiState.win_pos: HashMap<WinId, (f32, f32)>` and `win_min: BTreeSet<WinId>`: two more
  per-feature maps (I3), keyed by `WinId`, which for a pinned file is its **index**
  (`pinned_win(i)`, I8). Drag pinned file 2, unpin file 1, and file 2's position and folded
  state now belong to a different file.
- A post-pass in `derive` that overrides rects and bodies after layout, next to
  `home_win`'s post-pass in the view (I16): two places that patch the layout afterwards.
- `Workbench.win_drag` beside `drag`, `mid_drag`, `map_drag` (C3): four drag fields; an
  `enum Drag { Canvas, Middle, Minimap, Window(WinId) }` would be one.
- A fifth copy of `if !set.remove(&k) { set.insert(k); }` (M8), a new `debug_selector`
  (`win-{id}`) whose test builds the name with `Box::leak` (I13), and
  `WinEvent::Minimise` next to `WinEvent::Park` (same gesture, chosen by `w.kind` in the
  view).

## Not covered

- `markdown.rs` (875 lines) beyond function lengths and callers; the bodies of the
  `views/menu/*.rs` renderers; `views/input.rs`, `views/stats.rs`, `views/fit.rs`;
  `route.rs` internals. Nobody read these.
- No runtime measurement of anything. Every performance finding is a mechanism read from
  code; `CLERSE_FRAME_STATS` exists and should decide I1, I12, I19 and M15.
- C1's mislabel was not reproduced in a running app.
- `cargo test --workspace` and `cargo fmt --check` were not run; only the two crate-scoped
  commands listed at the top.
