# Component map: artifact canvas → `clerse-theme` (C0, 2026-12-08)

Which `clerse-theme` piece draws each element of the artifact's canvas page (`artifact/index.html`, the `.play`
screen; the Hub is `menu.js` / night 1 and not here). Before writing any UI piece, find its row; a new shape or
component goes in `clerse-theme` with a gallery entry (Rules: "Reuse before writing").

**Maintained by every UI batch:** a batch that adds, replaces or retires a component updates the rows it touches
(the Rust column and notes) in the same commit. Batch ids are `docs/plans/port-run-2.md` "Batches".

Paths: `TH/` = `crates/clerse-theme/src/`, `c/` = `TH/components/`, `s/` = `TH/shapes/`. "IX n" = `index.html`
line n. "new in C0" pieces are on gallery page 3 (`clerse --fixture gallery-parts`).

## Frame, rail, bars

| Artifact element | Rust (theme) | Notes |
|---|---|---|
| Clay frame + popouts `.clf .cclay` IX 1238 | `c/frame.rs` `frame`, `FrameNotch`; `s/frame.rs` `canvas_outline`, `paint_frame` | done |
| Dot grid `.dots` IX 310, cursor dot stream IX 2141 | `s/lines.rs` `paint_dot_grid(_around)`; stream colours `tokens` `STREAM_*` | done |
| Rail `.rail` IX 1241-1266 (logo, Add, `?`, Waiting, Clerse, Settings) | `c/rail.rs` `rail`, `RailAction` (Home, New, Keys, Inbox, Clerse, Settings) | done (C1); Clerse button icon `Icon::ClerseOutline` |
| Rail `?` keycap `.rl-keys` IX 1263 | `c/rail.rs` (plain Geist Mono 15 medium `?`, no chip: the CSS says no fill) | done (C1) |
| Keys sheet (`?`) | `c/menu.rs` `keys_sheet`, `keys_panel` | C4: content only |
| Crumb `.pcrumb` IX 1267 + chat switcher | `c/frame.rs` `crumb`, `Crumb`; `tokens::SWITCHER_W` | done |
| Bottom bar `.pzoom` IX 940 (zoom, Tidy, Section, Focus, Add) | `c/frame.rs` `bottom_bar`, `BarAction` | C11 (Section), C14 (Tidy) |
| Add menu `.pzoom .pb-menu` IX 1297-1300, opened from the rail's Add as `.rl-drawer` (`addOpen` IX 4878) | `c/rail.rs` `DrawerRow`; `s/frame.rs` `rail_drawer` | C2a: rows Chat / Note / Image / File |
| Minimap `.pmap` IX 1280-1292 | `c/frame.rs` `minimap_header(_on)` (open: dash; folded: "Map +", the whole tab opens), `corner_popout` / `corner_tab_popout`, `minimap_tile`, `minimap_lines`, `minimap_viewport` | done (C28): `fit::MapFit` (250 down to 170 wide beside the bar, else the 88 x 44 tab), `chrome::MapProjection` (artifact `drawMap` fit, at most 0.06) |
| Launch splash `.wsplash` IX 5315 | `TH/mark.rs`, `mark_data.rs`, `motion.rs` | C28 verifies |

## Chat window

| Artifact element | Rust (theme) | Notes |
|---|---|---|
| Chat window `.play .cwin` IX 399, body `.cwin-body` IX 368 | `c/window.rs` `window_frame`, `WindowFrame`, `window_shadow` | C5 default size is app state |
| Folder tab / head `.cwin-head` IX 360, 400 (`cursor: grab`) | `c/tab.rs` `folder_tab`, `TabLead`, `Pill`; `s/tab.rs` | drag zone + cursor: `c/hit_zones.rs` `HitZone::Head` (new in C0); built in C8: `WindowFrame::on_head_down` makes the free head row (tab to controls) the zone with the grab cursor; `canvas::drag` (`Hold::Move`, `movable`, `keep_reachable`, one undo step "move chat") |
| Window controls `.cwin-ctl` IX 366 (min, Expand, close) | `c/window.rs` `WindowFrame::controls`, `on_minimize`, `on_maximize`, `on_close` | done (C12): a chat's arrows send `WinEvent::Expand` (`canvas::expand`); a branch's or View's still open the focus stage. Each control carries a `debug_selector` `win-<name>-<id>` for tests |
| Resize handles `.rs-r` / `.rs-b` / `.rs-c` IX 1081-1084 | `c/hit_zones.rs` `HandleSpec::CHAT`, `zone_at`, `handle_host`, `HitZone::cursor` (new in C0) | C6 (resize), C7 (double-click reset: built, `canvas::resize::reset`). The handles hang off `.cwin-body` (below the head): pass the head height to `zone_at` |
| Folded chat `.cwin.min` IX 408-412 | `c/stack.rs` `folded`, `folded_pill`, `minimised_view` | done |
| Full screen `.cwin.maxed` IX 416-420 | `c/window.rs` `WindowFrame::expanded`, `expanded_shadow` (token `EXPANDED_SHADOW_A`; gallery parts); layout is app state: `canvas::expand` (`full_screen`, `Expand`, `Scene::expanded`, `select::drawn_rects`), column `chat/window/mod.rs` `expanded_column` / `expanded_composer` | done (C12): no fold control, canvas fill + deep shadow, column 1000 px, composer 1032 px, zoom 80 % (320 ms cubic glide), Views / View links / pinned files / minimap not drawn, left popups shut. Radials hide in full screen (C17, `Scene::is_expanded`); the artifact's left popup "inside" variant is not ported (port-gap-map row 41) |
| Chat description row + field `.cdesc` IX 5156-5168 | `c/about.rs` `about_row`, `about_form`, `about_field_min_h`; tokens `ABOUT_*`; gallery parts page | C19u (done): `clerse-ui` `chat/window/about.rs` places it above the messages (one line high), `chat/note_editor.rs` `Field` is the editor (2 rows, scrolls past 6, `about_field_max_h`); a stored newline reads as a space in the row; the empty row's dotted underline is a solid one (gpui has no dotted); fixture `canvas-description` |
| `/clear` divider (no artifact piece: `clearSoft` empties the window; owner ruling keeps the messages above a divider, ADR 0015) | `c/content.rs` `divider_row` (gallery parts); `Item::Cleared` | C21u (done) |
| Your message `.cwin .bubble` IX 370, 564 | `c/content.rs` `bubble`, `bubble_with` | done |
| Reply prose `.cwin .prose` IX 371 + Markdown | `c/content.rs` `prose`; `c/markdown.rs` `markdown` | done |
| Hover message actions `.mact` IX 565 (retry, edit, copy) | `c/message_actions.rs` `message_actions`, `MsgAction` (C18; icons `MsgRetry` / `MsgEdit` / `MsgCopy`) | done (C18): `chat/window/actions.rs` shows it, 260 ms hide (`HoverHold`) |
| Bubble edit form `.bubble.editing`, `.bedit-acts` IX 571-578, `editBubble` IX 2440 | `c/message_actions.rs` `message_edit_form` around a `NoteEditor::field` | done (C18) |
| Attempts `‹ n/N ›` `.batt` IX 1307-1314, `attDraw` IX 2419 | `c/attempts.rs` `attempts_pill`, `Attempts` (new in C0) | done (C18): `Item::User { attempts }`, "ran tools" mark included |
| Tool rows / groups `.tgroup` `.trow` IX 537-546 | `c/content.rs` `tool_row`, `quiet_row`, `tool_dash`, `tool_folded`, `ToolMark` | done |
| Permission card + AskUserQuestion | `c/content.rs` `permission_card(_with)`, `PermOption`; `c/choice.rs` `choice` | done |
| Plan card / Progress items | `c/content.rs` `plan_card`, `plan_card_with`, `progress_list`, `progress_items`, `plan_note`, `PlanMark` | done (C25u): one Progress tab per chat (`progress_list`, `progress done/total` title, inline `Add a step` input); `plan_card_with` adds `Pin to View` / `Dismiss` footer; card hides to `plan_note` while pinned |
| Countdown bar (permission wait) | `c/content.rs` `countdown_bar` | done |
| Drop zone `.cdrop` IX 468 | none (app draws) | unchanged |
| Subagent strip `.cagents` IX 5255, panel `.ag-panel` IX 5271 | `c/agents.rs` `agent_bar`, `agent_panel`, `agent_detail`, `agent_strip`, `AgentTabView`, `AgentDot`; tokens `AGENT_*`; gallery parts page | done (C24b): `clerse-ui` `chat/agents.rs` (Book: list per chat root, open / pick / clear finished, strip data), `chat/window/strip.rs` draws it above the head (`Win::agents`), `app/workbench/agents.rs` (clicks, camera glide, quiet in full screen). The panel drops down over the chat in full screen. Not ported: the eye's turning (gpui cannot rotate a div), the tabs' sideways scroll (labels are cut to fit instead). Effort is not shown: the daemon never reports a subagent's effort. |

## Composer

| Artifact element | Rust (theme) | Notes |
|---|---|---|
| Composer `.ccomposer` IX 372, 989 | `c/composer.rs` `Composer::full`, `Composer::compact`, `ComposerHit` | done |
| Attachment chips `.cchips` IX 452, `.bfiles` IX 466 | `c/composer.rs` `Composer::chips`; `c/content.rs` `attach_button`, `attach_icon` | done |
| Queue `.cqueued` IX 47 | `c/composer.rs` `Composer::queue` | done |
| `+` menu / model picker `.cpop`, `.mpick` IX 1031, 1068 | `c/popover.rs` `popover`, `PopoverRow`, `Popover::columns`; `Composer::menu` | C3 (done): `+` rows Upload a file / Add an image / New note / btw, notes as `PopoverRow::right`; fixture `canvas-plus` |
| Context meter + pop `.cmeter`, `.ctxpop` IX 807 | `c/basic.rs` `context_meter`; `Composer` context rows | done |
| Mode pill `.cwin-ctl button.pmode` IX 993-1000 | `c/mode_pill.rs` `mode_pill`, `PillTone`, `ModePill`, `mode_pill_width`; `WindowFrame::mode_pill` draws it first in the head controls | C23u (done): `chat/mode.rs` maps ask / auto to `Quiet`, plan to `Plan`, bypass to `ApprovalsOff`; the pill sits in every chat and branch window's head (not in the composer), shows the daemon's stored mode (`Win::mode`), click = next mode via `chat.set_mode`, ctrl-l = plan on / off |
| Approvals-off cue (Bypass) IX 999-1000 | `c/mode_pill.rs` `PillTone::ApprovalsOff` (new in C0) | the artifact's only Bypass cue is the pill's brick look (IX 2208, 3902, 3975 are behaviour, not visuals) |
| `/` and `@` suggestion list `.cpop.csug` IX 1047-1060 | `c/suggest.rs` `suggest_list`, `SuggestGeom`, `suggest_scroll`, `suggest_content_w`, `SuggestRow { dimmed }` (`.na` terminal-only rows), `suggest_message` + `suggest_message_geom` (`.csug-msg`, C20b); `s/bumps.rs` `top_bulge` (new in C0); placed on the box by `Composer::suggest`, rows report `ComposerHit::Suggest(i)` (C20b) | C20b (slash), C22u (`@file`: same list; `Kind::File` in `chat/slash.rs`, the pure `@word` query in `chat/mention.rs`, no new piece) |

## Branches, Views, side popups, radials

| Artifact element | Rust (theme) | Notes |
|---|---|---|
| Branch window `.bwin` IX 70-154 | `c/window.rs` `window_frame` (same as chats) | C13 built: placement at the parent's bottom-right corner + 24, siblings stacked (`canvas::branches::place`, used by `layout::workbench`; derive moves an unsaved branch with its parent), nudge (`branches::nudge`, run on every drop in `drag::with_pushes` before C10's push, the dragged branch pinned) and the new branch's spot saved when it shows (`Workbench::place_new_branch`, no undo step); resize / drag share `c/hit_zones.rs` (head drag built in C8: "move <name>"). Hover branch icon `.bhandle` IX 2831: hidden in the artifact (IX 65, owner: no fork icon on replies), not built |
| Branch / View lines `.blinks` IX 68-69, `path.vlink` IX 890 | `c/frame.rs` `connector`, `LineKind`; `s/lines.rs` `boxy_line`, `paint_boxy_line`, `paint_dashed_line` | done; C13: a branch line is the artifact's `elbow` (`canvas::branches::elbow`, from the parent's side facing the branch into its near side, 76 px down at most), painted under the windows, not routed |
| View window `.tfloat` IX 652, `.tview` IX 691, head `.dv-head` IX 854 | `c/window.rs` `WindowFrame::viewer`; `c/stack.rs` `tab_stack`, `StackTab` | done |
| Note tab `.tv-note` IX 754, `vwNewNote` IX 3749 | none in theme (it is a text editor, not a drawn shape): `clerse-ui` `chat/note_editor.rs` (gpui element) over `chat/note_buffer.rs` (pure); token `NOTE_PLACEHOLDER` | C2b: wrap, caret, selection, clipboard, undo; saved by `view.update`, debounced 500 ms and on blur; a new empty note takes focus |
| View tabs / chips `.tf-t` IX 659-669, in a floating View IX 707-709 (IX 278 is the tiled `.sptile` variant) | `c/stack.rs` `tab_stack`; `tokens` `VIEW_CHIP_*` | done |
| View resize handles `.tview .rs-*` IX 717-719 | `c/hit_zones.rs` `HandleSpec::VIEW`, `resize_handles` | built in C7 on C6's path (`canvas::resize`: `handle_spec`, `Sizable::View` min 300 x 220); double-click resets to the derived size (IX 3694) |
| View diff / file bodies | `c/diff.rs` `diff_split`, `diff_stacked`, `diff_block`; `c/markdown.rs` | done |
| View image tab `.tv-img` IX 748-749 (checkerboard, image fitted), bar `.tv-bar` IX 750-753 (name · W×H, Replace) | `c/image_view.rs` `image_view` (checkerboard, bar, Replace); tokens `IMAGE_CHECK_*`; `clerse-ui` `viewer` decodes once and caches | built in C1fix: the Replace click picks a file and swaps the tab's picture |
| Section frames (per chat) | `c/stack.rs` `section`, `section_fill`, `section_with_detail` | C9 built: the frame fits its windows where drawn (`canvas::layout::row_fill`, refit in derive; IX `C.fitSection`); a chat's head drag carries its section (`canvas::drag::carried`: its branches and Views; IX `moveOwned`), one undo step "move chat". C10 built: overlap push-down with mover precedence (`canvas::relax::relax`, `drag::with_pushes`, GAP = 80, E = 0.5, 8 px heading tie-break, 16 passes; pushes join the drop's one `canvas.set` and undo step, landing at once with no window-glide path). C11 built: the bottom bar's Section button toggles the frames (`Scene::drawn_sections` is empty while hidden; the button looks the same on and off, as in the artifact) |
| Left popup shell `.vlib` IX 189-197, `.cside` IX 473-480, `.tpanel` IX 629-640 | `c/left_popup.rs` `left_popup`, `left_popup_rect`, `left_popup_place`, `left_popup_origin`, `left_popup_outline`, `left_popup_seam` (new in C0; outline built on `s/frame.rs` `side_popout`) | one open at a time = app state (C15 / C16). `.inside` variant (border all round) not built: no batch needs it yet |
| btw panel `.cside` IX 473 | `clerse-ui` `btw/` draws it inside `c/left_popup.rs` `left_popup` (`left_popup_bottom_place` = `posSide`); `c/radial.rs` `popout_glyph` (clock, x) | built in C16: fill is the shell's `#221E1D`; `popout_clay` retired |
| Views list `.vlib` IX 189, `libPos` IX 3109 | `c/views_panel.rs` `views_list` (body) inside `left_popup`; `clerse-ui` `popups/views_list.rs` places it (`left_popup_place`), animates the close, slides the canvas (`panSide`) | built in C15: Tile button gone; one left popup = `Model::left_popup` (C16 added `LeftPopup::Btw(BtwMode)`) |
| btw history list | `c/btw_list.rs` `btw_history_list`, `BtwRow`, `BtwAction`; `clerse-ui` `btw/` (`window_asides`: inherit rule) | built in C16: rows inside the btw `left_popup`; the old history window is gone |
| Hover radials `.radial` IX 163-185, `mkRing` IX 3199-3240 (90 ms open, 200 ms linger: `FAN_OPEN_DELAY_MS`, `FAN_LINGER_MS`) | `c/radial.rs` `arc_fan`, `fan_item_centres`, `fan_hit`, `fan_item_at`, `fan_progress`; `s/bumps.rs` `arc_bump` (new in C0) | done (C17): `popups/radial.rs` draws them, `popups/fan.rs` holds the open / linger / close timing; the old `half_ring` / `RingButton` / `RADIAL_DISC` set is deleted |
| Radial round button `.rbtn` IX 174-180 (badge `.rn`) | `c/radial.rs` `round_button`, `RoundButton` (new in C0) | used by the fans (C17) |
| Tooltips | `c/views_panel.rs` `text_tip` | done |
