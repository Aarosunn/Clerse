# Component map: UX page → `clerse-theme` (updated 2026-12-19, overnight run 3)

Which `clerse-theme` piece draws each element of the UX page (`docs/artifact/ux.html`, the `.play`
screen; the Hub is `docs/artifact/ux-menu.js` and not here). Before writing any UI piece, find its row;
a new shape or component goes in `clerse-theme` with a gallery entry.

**Maintained by every UI batch:** a batch that adds, replaces or retires a component updates the
rows it touches (the Rust column and notes) in the same commit.

Paths: `TH/` = `crates/clerse-ui/theme/src/`, `c/` = `TH/components/`, `s/` = `TH/shapes/`. Gallery
parts page: `clerse --fixture gallery-parts`.

## Frame, rail, bars

| UX element | Rust (theme) | Notes |
|---|---|---|
| Clay frame + popouts `.clf .cclay` | `c/frame.rs` `frame`, `FrameNotch`, `top_popout`, `bottom_popout`, `corner_popout`, `corner_tab_popout`, `popout`; `s/frame.rs` `canvas_outline`, `paint_frame` | done |
| Dot grid `.dots`, cursor dot stream | `s/lines.rs` `paint_dot_grid(_around)`, `paint_dot`; stream colours `tokens` `STREAM_*` | dot grid painted as one layer |
| Rail `.rail` (logo, Add, `?`, Waiting, Clerse, Settings) | `c/rail.rs` `rail`, `RailAction` (Home, New, Keys, Inbox, Clerse, Settings), `badge_count` | 64 px wide; zero badge hidden; Clerse icon `Icon::ClerseOutline` |
| Rail `?` keycap `.rl-keys` | `c/rail.rs` (plain Geist Mono 15 medium `?`, no chip) | done |
| Keys sheet (`?`) & modal scrim | `c/menu.rs` `keys_sheet`, `keys_panel`; `c/sheet.rs` `scrim` | modal over canvas, btw and Hub |
| Crumb `.pcrumb` + chat switcher | `c/frame.rs` `crumb`, `Crumb`; `tokens::SWITCHER_W` | done |
| Bottom bar `.pzoom` (zoom, Focus) | `c/frame.rs` `bottom_bar`, `BarAction` (`ZoomOut`, `ZoomReset`, `ZoomIn`, `Focus`) | Section and Tidy buttons removed |
| Rail Add drawer `.rl-drawer` | `c/rail.rs` `DrawerRow`; `s/frame.rs` `rail_drawer`, `paint_rail_drawer` | rows Chat / View only |
| Minimap `.pmap` | `c/frame.rs` `minimap_header(_on)`, `corner_popout` / `corner_tab_popout`, `minimap_tile`, `minimap_lines`, `minimap_viewport` | starts folded to `"Map"` tab; `fit::MapFit` (250 down to 170 wide) |
| Launch splash `.wsplash` | `TH/mark.rs`, `mark_data.rs`, `motion.rs` | done |

## Chat window

| UX element | Rust (theme) | Notes |
|---|---|---|
| Chat window `.play .cwin`, body `.cwin-body` | `c/window.rs` `window_frame`, `WindowFrame` (`tile`, `clay`, `loose`, `tiled_view`, `viewer`, `expanded`), `window_shadow`, `body_shadow`, `expanded_shadow` | default size in `clerse-ui` `canvas/sizes.rs` |
| Folder tab / head `.cwin-head` | `c/tab.rs` `folder_tab`, `FolderTab`, `TabLead`, `Pill`; `s/tab.rs` `paint_tab`, `paint_body`; `s/section.rs` `tile_tab_outline` | `WindowFrame::on_head_down`, `on_tab_down`, `on_title_double_click`, `title_field`; `canvas::drag` |
| Window controls `.cwin-ctl` (min/fold, Expand, close) | `c/window.rs` `WindowFrame::controls`, `on_minimize`, `on_maximize`, `on_close`, `mode_pill`, `chain` | each control carries a `debug_selector` `win-<name>-<id>` |
| Resize handles `.rs-r` / `.rs-b` / `.rs-c` | `c/hit_zones.rs` `HandleSpec::SECTION`, `HandleSpec::VIEW`, `resize_handles`, `HitZone`, `RESIZE_TIP` | `canvas/resize.rs` (`HandleSpec::CHAT`, `zone_at`, `handle_host` retired) |
| Floating scrollbars `.cwsb` | `c/scrollbar.rs` `floating_scrollbar`, `floating_scrollbar_frac`, `FloatingScrollbar`, `ScrollbarGeom`, `ScrollbarState`, `ScrollAxis`, `scroll_pill_opacity` | attached via `WindowFrame::floating_scroll_v` / `floating_scroll_h`; vertical pill drags and lit track pages |
| Folded chat `.cwin.min` | `c/stack.rs` `folded`, `folded_pill`, `minimised_view`; `s/tab.rs` `paint_folded` | 32 px strip |
| Full screen `.cwin.maxed` | `c/window.rs` `WindowFrame::expanded`, `expanded_shadow` | `canvas/expand.rs`; zoom 80%, Views and minimap hidden |
| Chat description row + field `.cdesc` | `c/about.rs` `about_row`, `about_form`, `about_field_min_h`, `about_field_max_h` | `clerse-ui` `chat/window/about.rs`; `NoteEditor` field |
| Your message `.cwin .bubble` | `c/content.rs` `bubble`, `bubble_with` | done |
| Reply prose `.cwin .prose`, hidden `.rfold`, edited `.rmark` | `c/content.rs` `prose`, `hidden_reply_line`, `reply_edit_mark`; `c/markdown.rs` `markdown` | hidden reply is a 2 px line; edit mark toggles original |
| Hover message & reply actions `.mact` / `.ract` | `c/message_actions.rs` `message_actions`, `MsgAction`, `reply_actions`, `ReplyAction`, `message_actions_w`, `reply_actions_w` | `chat/window/actions.rs`; 260 ms hide (`HoverHold`) |
| Bubble / reply edit form `.bubble.editing`, `.bedit-acts` | `c/message_actions.rs` `message_edit_form`, `message_edit_form_mode`, `EditMode`, `EditEnd` | wraps `NoteEditor` |
| Attempts `‹ n/N ›` `.batt` | `c/attempts.rs` `attempts_pill`, `Attempts` | includes "ran tools" mark and docked-branch green icon |
| Tool rows / groups `.tgroup` `.trow` | `c/content.rs` `tool_row`, `tool_row_warned`, `also_edited_line`, `warn_mark`, `quiet_row`, `tool_dash`, `tool_folded`, `ToolMark` | done |
| Multi-item tool group panel `.tpanel` | `c/tools_panel.rs` `tools_list`, `ToolsRow` (inside `c/left_popup.rs` `left_popup`) | `clerse-ui` `popups/tools_panel.rs`, 300 px left of chat |
| Permission card + AskUserQuestion | `c/permission.rs` `permission_card`, `permission_card_with`, `permission_card_with_soon`, `permission_card_reply`, `perm_key_button`, `perm_timeout_soon`, `perm_timeout_label`, `PermOption`; `c/choice.rs` `choice` | split out of `content.rs`; inline prompt, 9-line diff, `r` reply box, countdown |
| Plan card / Progress items | `c/plan.rs` `plan_card_with`, `plan_pill`, `progress_list`, `plan_note`, `PlanMark` | split out of `content.rs`; floating `plan_pill` in chat, `progress_list` in Progress View |
| Countdown bar (permission wait) | `c/content.rs` `countdown_bar` | done |
| Drop zone `.cdrop` | none (app draws) | `clerse-ui` `chat/attach.rs` |
| Subagent strip `.cagents`, panel `.ag-panel` | `c/agents.rs` `agent_bar`, `agent_panel`, `agent_detail`, `agent_strip`, `AgentTabView`, `AgentDot` | `clerse-ui` `chat/agents.rs`, `chat/window/strip.rs` |

## Composer

| UX element | Rust (theme) | Notes |
|---|---|---|
| Composer `.ccomposer` | `c/composer.rs` `Composer::full`, `Composer::compact`, `ComposerHit` | multi-line `NoteEditor`, max 110 px |
| Attachment chips `.cchips`, `.bfiles` | `c/composer.rs` `Composer::chips`; `c/content.rs` `attach_button`, `attach_icon`, `AttachKind` | done |
| Queue `.cqueued` | `c/composer.rs` `Composer::queue` | 3 shown + `"+N more"`, 380 ms handoff slide |
| `+` menu / model picker `.cpop`, `.mpick` | `c/popover.rs` `popover`, `PopoverRow`, `Popover::columns`; `Composer::menu` | `+` rows: Upload a file / Add an image / New note / btw |
| Context meter + pop `.cmeter`, `.ctxpop` | `c/basic.rs` `context_meter`; `Composer` context rows | 75% auto-compact warning, hover highlights segment and row |
| Mode pill `.cwin-ctl button.pmode` | `c/mode_pill.rs` `mode_pill`, `PillTone`, `ModePill`, `mode_pill_width`; `WindowFrame::mode_pill` | Ask / Auto / Plan / Bypass in chat and branch headers |
| Approvals-off cue (Bypass) | `c/mode_pill.rs` `PillTone::ApprovalsOff` | brick pill look |
| `/` and `@` suggestion list `.cpop.csug` | `c/suggest.rs` `suggest_list`, `SuggestGeom`, `suggest_scroll`, `suggest_content_w`, `SuggestRow`, `suggest_message`, `suggest_message_geom`; `s/bumps.rs` `top_bulge` | `chat/slash.rs`, `chat/mention.rs` |

## Sections, branches, Views, side popups, radials

| UX element | Rust (theme) | Notes |
|---|---|---|
| Tiled section frame + folder tab `drawSect` | `c/section.rs` `section_frame`, `SectionFrame`, `SectionState`, `SectionHit`; `s/section.rs` `section_outline`, `tile_tab_outline`, `paint_curves` (`Curve`, `CurvePath`); `c/stack.rs` `section`, `section_fill`, `section_with_detail` | rounded r=22 outline with folder tab, waiting turns brick; `clerse-ui` `canvas/section.rs`, `canvas/split_tree.rs`, `canvas/window_moves.rs`, `canvas/relax.rs` (`tidy.rs` removed) |
| Tile / card landing box `.bmark` | `c/section.rs` `landing_box` | see-through brick drop preview for branch tiles, main chat flip, Views window and View cards |
| Drag ghost `.vghost` | `c/ghost.rs` `drag_ghost` | window-shaped preview for card drags, version counter pull-out and Ctrl+drag |
| Branch tile `.bwin` | `c/window.rs` `window_frame` (`tile(true)`, `branch_point`) | tiled in section (`canvas/section.rs`); outside-section fallback in `canvas/branches.rs`; close-branch with undo kept |
| Branch / View lines `.blinks`, `path.vlink` | `c/frame.rs` `connector`, `LineKind`; `s/lines.rs` `boxy_line`, `paint_boxy_line`, `paint_dashed_line` | skipped inside tiled sections; drawn for free branches and linked Views |
| Views window `.vpanel` | `c/views_window.rs` `views_window`, `ViewsWinHit` | one per chat, brick tab `"name · n"` with `+` and fold; `clerse-ui` `canvas/views_window.rs`, `viewer/panel.rs` |
| View card (tiled & loose `.vcard`) | `c/window.rs` `WindowFrame::viewer`, `tiled_view`, `loose`, `chain`; `c/stack.rs` `tab_stack`, `StackTab` | one item per View; tiled cards show chain + minimise, loose cards show chain + close |
| Note card `.tv-note` | none in theme: `clerse-ui` `chat/note_editor.rs`, `chat/note_buffer.rs`, `viewer/note.rs`; token `NOTE_PLACEHOLDER` | grows with text, debounced `view.update` save |
| View resize handles `.rs-*` | `c/hit_zones.rs` `HandleSpec::VIEW`, `resize_handles` | `canvas/resize.rs`; min 300×220, double-click resets |
| View diff / file / empty cards | `c/diff.rs` `diff_split`, `diff_stacked`, `diff_block`; `c/code.rs` `code_row`, `blank_card`; `c/markdown.rs` | diff side-by-side at >=480 px else stacked; `blank_card` is the empty image/file Drop + Choose state |
| View image card `.tv-img` | `c/image_view.rs` `image_view` | checkerboard backdrop, caption `w × h`, Replace |
| Left popup shell `.vlib`, `.cside`, `.tpanel` | `c/left_popup.rs` `left_popup`, `left_popup_rect`, `left_popup_place`, `left_popup_origin`, `left_popup_outline`, `left_popup_seam`; `s/frame.rs` `side_popout`, `paint_popout` | one open at a time (`Model::left_popup`) |
| btw panel `.cside` | `clerse-ui` `btw/` inside `c/left_popup.rs` `left_popup`; `c/radial.rs` `popout_glyph`, `popout_button` | done |
| Views list `.vlib` | `c/views_list.rs` `views_list`, `ViewsRow` (inside `left_popup`) | split from `views_panel.rs`; `clerse-ui` `popups/views_list.rs` |
| btw history list | `c/btw_list.rs` `btw_history_list`, `BtwRow`, `BtwAction` | inside the btw `left_popup` |
| Hover radial `.radial` (left only) | `c/radial.rs` `arc_fan`, `fan_item_centres`, `fan_hit`, `fan_progress`, `round_button`, `RoundButton`; `s/bumps.rs` `arc_bump` | `popups/radial.rs`, `popups/fan.rs`; right radial and branch handle removed |
| Tooltips | `c/tooltip.rs` `text_tip` | split from `views_panel.rs` |
