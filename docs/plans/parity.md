# Parity: UX page vs Rust app (2026-12-19, reading only)

What it is: every behaviour of `artifact/ux.html` (+ `ux-menu.js`, `ux-menu.css`) as one testable row, with its state in the app. No build or test was run. Last commit under `crates/`: 90f1f27 (2026-12-11); UX changes after it are not in the app.

**Lanes:** P protocol+daemon · C canvas · M chat window · V Views · S Settings, Hub, sidebar, menus, popups.
**app:** `done` = code plus a named test exist (found by grep and module docs; the page's px/ms values were NOT re-measured) · `part` = some of it · `missing` · `differs` = app does something else · `part?` = could not verify, the unknown is stated.
**Anchors** are under `crates/`: `UI/` = clerse-ui/src, `TH/` = clerse-theme/src, `D/` = clerse-daemon/src, `P/` = clerse-protocol/src. A path that does not exist yet is where the code should go.
**UX source:** `x:` = ux.html, `mj:` = ux-menu.js, `mc:` = ux-menu.css; the text after it is what to grep.
**proof:** a test name (exists) or, if not done, the test to write: U pure unit · G gpui visual · S daemon socket · F fixture shot.


## P · Protocol + daemon

| id | behaviour | UX source | app | app anchor | needs | proof |
|---|---|---|---|---|---|---|
| P1 | Per chat section layout is stored and returned: width, height, main column width, split tree, Views tree, Views folded, section folded, Views window name, flipped. New `WindowKind::Section{root}` payload in `CanvasLayout`, sent by `canvas.get/set`. | x:sectSave | missing: CanvasLayout has camera and flat windows only | P/records.rs CanvasLayout, D/data/store.rs |  | S: set then get returns every field after restart |
| P2 | A View holds exactly one item: `view.create` with the same kind+title in a chat returns the existing one; a newer edit of the same file replaces its diff; Views never merge. Stored tabbed Views are split one per tab by migration. | x:vwOwn | differs: View has `tabs: Vec<ViewTab>` | D/features/views.rs, P/records.rs View |  | S: two edits of one file leave one View with the new diff |
| P3 | A View records where it sits: inside the chat's Views window or loose on the canvas (x,y,w,h). | x:vcard | missing | P/records.rs View or WindowPlacement | P1 | S: loose flag survives restart |
| P4 | A chat can have an empty Views window (opened, no View in it) that persists; one per chat. | x:vopen | missing | P/records.rs section layout | P1 | S: open, restart, still open |
| P5 | Closed and minimised Views stay listed per window with their state; reopening restores one. | x:vwGone | done | D/features/views.rs view.restore |  | the_views_list_shows_the_views_made_in_the_window_in_any_state |
| P6 | An image or file View can be created empty and filled later (`view.update` sets media/data/path). | x:Drop an image | part?: view.create/update exist; empty image/file payload not checked | D/features/views.rs |  | S: create empty image View, then fill it |
| P7 | A reply carries a `hidden` flag, set and cleared by a new call; history sent to Claude is unchanged. | x:rfold | missing | P/records.rs Node, D/features/chat.rs |  | S: hide, list, unhide; transcript identical |
| P8 | A reply carries an owner display edit (text); the original stays and is what Claude has. | x:editReply | missing | P/records.rs Node, D/features/chat.rs |  | S: set and clear the display text; original unchanged |
| P9 | A branch can be stored as docked (shown only on its message's version switcher) or as its own tile; the flag persists and undoes. | x:dockB | missing | P/records.rs Node or section layout | P1 | S: dock, restart, still docked |
| P10 | A retried or edited attempt can be promoted to its own branch without copying its turns. | x:attOut | missing | D/features/chat.rs |  | S: promote attempt 2; it lists as a branch, the other stays |
| P11 | Editing your message as "new version" with empty text keeps the current one and adds an attempt at the same parent. | x:editBubble | done: turn.resend + attempts | D/comm/socket.rs turn.resend |  | a_resend_of_a_resend_is_an_attempt_of_the_same_message; G: N/N after send |
| P12 | A branch is auto-named from its first message (32 chars or fewer); a chat title is its first message (80 or fewer), later a short auto title (46 or fewer); a user rename always wins. | x:niceTitle | part?: chat.update stores titles; auto-title step not found | D/features/chat.rs |  | S: rename then turn; title unchanged |
| P13 | Chat description (200 chars or fewer) is written only by the owner unless asked; a branch takes one from its first message. | x:cdesc | part: chat.describe exists; branch auto description not found | D/features/chat.rs |  | S: new branch has a description |
| P14 | A project holds several chats; a closed chat keeps running, is stored as closed and can be reopened. | x:closeChat | part: chats exist, close is UI-side; persisted closed state not found | D/features/chat.rs, UI/state/chats.rs |  | S: close, restart, stays closed; restore |
| P15 | `/clear` starts a fresh session in the same window; branches detach as own chats labelled "forked from a cleared chat"; Views stay; title "New chat". | x:clearSoft | part: chat.clear exists and keeps the window with a divider; branch detach and title reset not found | D/features/clear.rs |  | S: clear a chat with a branch; branch becomes its own root |
| P16 | Permission mode per chat/branch: the page cycles auto, plan, bypass; the app cycles ask, auto, plan, bypass. | x:perm-mode | differs: app adds Ask (keep, see Open calls) | UI/chat/mode.rs |  | a_click_cycles_ask_auto_plan_bypass_and_round |
| P17 | btw history: list, delete with restore, pin as note, turn into branch; a branch lists its parent's up to the fork. | x:btwFor | done | D/features/btw.rs |  | a_btw_turns_into_a_branch_once_then_jumps_to_it |
| P18 | Deny with a written reason is sent back to Claude as the tool's denial message. | x:tell Claude why | part?: permission.respond has a message field; UI never sends custom text | D/control/permissions.rs |  | S: deny with text reaches the fake CLI |
| P19 | Collections: stored list with Inbox first, add, delete (canvases go to Inbox), reorder. | mj:COLLECTIONS | done | D/features/collections.rs |  | collections_are_added_moved_deleted_and_restored_with_their_canvas |
| P20 | Sending in an archived canvas restores it to Recent in its old collection; opening does not. | mj:noteSend | done | D/features/chat.rs |  | restoring_an_archived_workspace_keeps_its_collection |
| P21 | "Always allow" rules are listed, removed and restored; they cover the whole tool in one canvas until the daemon restarts. | mj:RULES | done | D/data/store/allow_rules.rs |  | a_removed_rule_asks_again_and_comes_back_with_its_id_and_time |
| P22 | Cost report over 30 days: per day, model, canvas, chat/section, token kinds. | mj:cSum | done | D/data/store/cost.rs usage.cost |  | cost_report_includes_btw_asides_in_every_total |
| P23 | Usage and cost per provider (Claude, Antigravity, Codex). | mj:USAGE | part: Claude only | D/features/usage.rs |  | none for v0 (Claude only) |
| P24 | Approval timeout 10-120 s and "deny and keep going" / "deny and stop". | mj:WHEN | done | D/control/permissions.rs, settings.set |  | only_stop_stops_the_turn_on_a_timeout |

## C · Canvas

| id | behaviour | UX source | app | app anchor | needs | proof |
|---|---|---|---|---|---|---|
| C1 | Zoom 0.2-2.0, home 0.9, ctrl/meta+wheel zooms about the pointer (factor exp(-dy*0.003)). | x:ZOOM_HOME | part: home 0.9 confirmed; limits not checked | UI/canvas/camera.rs |  | a_fresh_project_is_centred_at_home_zoom_once |
| C2 | Bottom bar: -/+ step 10% snapping, % resets to 100%, 220 ms glide. | x:zoomTo | done | UI/app/chrome.rs |  | U: existing camera tests; G: button clicks |
| C3 | Bottom bar holds only Focus and zoom (width 300); Section and Tidy are gone. | x:.pzoom | differs: BarAction still has Section and Tidy | TH/ BarAction, UI/app/chrome.rs |  | F: bar shot |
| C4 | Middle drag, Space+drag and Shift+drag pan, also over windows. | x:spaceDown | part: middle drag; Space and Shift drag not found | UI/app/workbench/mod.rs |  | U: shift-drag on a window moves the camera only |
| C5 | Shift+H/J/K/L pans a quarter screen (held 0.12), eased 0.22 per frame. | x:kpStep | missing | UI/canvas/camera.rs |  | U: one press moves 25% of the view |
| C6 | 24 px dot grid shared with window frames. | x:dot grid | part?: dot painting exists in TH/shapes; spacing and frame sharing not checked | TH/shapes |  | F: canvas shot |
| C7 | Pointer leaves a brick dot stream (life 0.7 s); clicking bare canvas splashes. | x:streamStep | part: splash on click has a test; stream life not checked | TH/shapes, UI/app/workbench/mod.rs |  | a_click_splashes_a_disc_and_droplets |
| C8 | Camera fit: 320 ms, zoom clamped 0.4-1, keeps zoom if 0.7 or more, 50 top and 74 bottom clearance. | x:camFit | part: 320 ms and 0.4 confirmed; clearances not checked | UI/canvas/camera.rs, fit.rs |  | U: fit keeps zoom 0.8 |
| C9 | Focus button dims all other windows to 0.18. | x:focusStage | done | UI/canvas/scene.rs |  | a_chat_windows_focus_button_flips_focus_like_z_and_stays_on_the_canvas |
| C10 | Camera and window places persist per workspace. | x:sectSave | done | UI/canvas/save.rs |  | a_saved_camera_comes_back_once_per_opening_after_the_layout_loads |
| C11 | Canvas undo/redo (u, ctrl-r), 60 steps, not in text fields; messages "nothing to undo", "cannot undo X: it is gone". | x:UNDO | done; exact messages not checked | UI/undo.rs |  | a_branch_dropped_on_its_sibling_nudges_it_in_one_save_and_undo_step |
| C12 | Map starts folded to a "Map" tab, opens 250x148 bottom right when 170 px or more is free. | x:.pmap | part: minimap and tab done; folded-at-start not checked | UI/app/chrome.rs |  | U: fresh model has map hidden |
| C13 | Press or drag on the map pans, scale frozen while dragging. | x:drawMap | part: press-to-pan exists; frozen scale not checked | UI/app/chrome.rs |  | a_click_on_the_minimap_centres_that_point |
| C14 | New chat size min(860,W-140) x min(900,H-200) at home zoom, min 390x250, top at view+122. | x:homeSize | part?: app has a home-size rule; numbers not compared | UI/canvas/sizes.rs, layout.rs |  | U: sizes for a 1600x1000 window |
| C15 | A new chat is placed 120 below the previous chat's whole tree. | x:placeBelow | part?: placement exists; gap not checked | UI/canvas/layout.rs |  | U: second chat y |
| C16 | Pressing a window selects its chat; other chats dim to clay colours. | x:.dim | part?: dimming exists; clay palette not checked | UI/canvas/scene.rs |  | F: two chats shot |
| C17 | Chats never overlap (gap 80): the dragged one stays, others take the smallest push, 300 ms glide, never mid-drag. | x:relax | part: push done; 300 ms glide missing | UI/canvas/relax.rs |  | a_chat_dropped_onto_another_pushes_it_and_one_undo_puts_both_back |
| C18 | Dragging a chat by its tab row moves it with its Views (lift scale 1.012, drop 0.22 s, 140 px stays reachable). | x:lift | part: move and carry done; lift and drop motion not found | UI/canvas/drag.rs |  | a_head_drag_carries_the_chats_view_and_saves_both_once |
| C19 | Right, bottom and corner handles resize; double-click restores default size with a 360 ms glide. | x:.rs-c | part: resize and reset done; glide not found | UI/canvas/resize.rs |  | a_drag_on_the_corner_handle_resizes_the_chat_and_saves_once |
| C20 | Expand: camera to 80%, window fills between top 58 and bar 62 with 8 px sides, Views and map hidden; again restores. | x:win-max | done | UI/canvas/expand.rs |  | an_expanded_chat_refuses_head_drag_reset_and_fold |
| C21 | A chat and its branches and Views are one section: rounded r=22 outline with a folder tab (32) drawn as one path, padding 14, gap 14, head 12, tab row 26. | x:drawSect | differs: app draws separate section frames around free windows | UI/canvas/layout.rs, TH/shapes | P1 | F: section with one branch and one View |
| C22 | Section tab dot shows chat state (idle, working, waiting, done); waiting turns the outline brick. | x:drawSect | missing | TH/shapes, UI/canvas/scene.rs | C21 | F: waiting section |
| C23 | Split-tree tiling: main chat is the left column (min 390); open branches (min 440) and one Views column (min 340, tile min 200) fill the rest; a new branch goes after the last branch, Views last. | x:tileNow | missing | UI/canvas/section.rs (new) | C21, P1 | U: rects for main + 2 branches + Views |
| C24 | Adding or removing a tile grows or shrinks the section by that width and refits the camera after 40 ms; minimums grow the section. | x:tAddTop | missing | UI/canvas/section.rs | C23 | U: width before and after a branch |
| C25 | A tile that leaves and returns gets its old place and share. | x:tRecall | missing | UI/canvas/section.rs | C23 | U: fold then unfold keeps ratio |
| C26 | Tile changes glide 260 ms ease-out cubic with clipping; a returning card fades in 200 ms; reduced motion is instant. | x:glideTo | missing | UI/canvas/glide.rs | C23 | U: tween values; reduced motion = 0 ms |
| C27 | Gutters between main and tiles and between splits drag to change shares; undo "resize in the section". | x:gutV | missing | UI/canvas/section.rs | C23 | U: gutter drag changes ratio, undo restores |
| C28 | Section right, bottom and corner edges resize the section. | x:layoutDefault | missing | UI/canvas/resize.rs | C23 | U: edge drag scales tiles |
| C29 | Double-click a gutter or edge restores the default layout; undo "default section layout". | x:layoutDefault | missing | UI/canvas/section.rs | C27, C28 | U: default after custom ratios |
| C30 | Dragging the section title moves the whole section; undo "move section". | x:move section | part: chat head drag carries Views and branches; no section title | UI/canvas/drag.rs | C21 | U: all tiles move by the same delta |
| C31 | Sections push each other as whole boxes (gap 80). | x:C.rects | part: relax works on chat groups, not section boxes | UI/canvas/relax.rs | C21 | U: growing section pushes neighbour |
| C32 | Fold a section to a 56 px bar; undoable and persisted. | x:foldSect | missing | UI/canvas/section.rs | C23, P1 | U: fold, restart state, undo |
| C33 | Section size, main width, tree, folds, Views name and flip come back after restart. | x:sectLoad | missing | UI/canvas/save.rs | P1, C23 | U: round trip |
| C34 | Dragging a branch tile by its header (6 px, 2+ tiles) shows a see-through brick landing box on the nearest edge; onto the chat means first to its right; drop glides 0.26 s; undo "move a tile". | x:.bmark | differs: branches drag freely | UI/canvas/drag.rs | C23 | U: drop side per pointer position; G: box |
| C35 | Dragging the main chat's tab past the section middle moves it to the other end; box preview, chat dims to 0.55; undo "move the chat". | x:move the chat | missing | UI/canvas/drag.rs | C23, P1 | U: drag past middle flips tiles |
| C36 | Outside a section, a branch opens at its parent's bottom-right corner (24/22 offsets) and nudges off siblings. | x:BCORNER | done; does not apply once sections exist | UI/canvas/branches.rs |  | a_first_branch_opens_at_its_parents_bottom_right_corner |
| C37 | A chat window folds to a 32 px strip; an expanded one cannot. | x:FOLD_STRIP | done; strip height not checked | UI/canvas/placement.rs |  | an_expanded_chat_refuses_head_drag_reset_and_fold |
| C38 | Scrollbars are floating pills outside the window's right and bottom edge, shown on scroll, fade after 1.1 s, draggable, track click pages. | x:.cwsb | part?: not searched beyond names; assume absent | TH/components/window.rs |  | G: scroll shows pill, fades |

## M · Chat window

| id | behaviour | UX source | app | app anchor | needs | proof |
|---|---|---|---|---|---|---|
| M1 | Window tab: status pill thinking / reading / editing / writing / running, waiting for you, failed, stopped, or idle age ("just now", "N min ago", "N h ago", "yesterday", date; refreshed 15 s). | x:ageText | part?: tab states exist; verb list and ages on the canvas not checked | UI/derive/windows.rs TabStatus |  | U: status text per state and age |
| M2 | A window frame pulses while it waits for you. | x:waiting | part?: waiting motion token exists | TH/motion.rs |  | F: two frames of a waiting window |
| M3 | Live turn time in the tab; under the reply when fresh, then fades and returns on hover; "stopped · Xs". | x:.tdur | part: turn time and stopped row done; fade and hover not checked | UI/derive/items.rs turn_ms |  | a_stopped_turn_shows_its_time_in_its_own_row_not_under_the_reply |
| M4 | Crumb workspace / title / branch; title opens the chat switcher (status dot, "n branches", state; arrows, Esc); workspace opens the Hub. | x:.chsw | done | UI/app/switcher.rs |  | the_crumb_title_opens_the_chat_switcher |
| M5 | Double-click renames chat/section tab, branch tab, Views window, View card (max 80; Enter or blur saves, Esc cancels, empty ignored); undoable. | x:inlineEdit | part: chat, branch and View rename done; section and Views window names missing | UI/app/rename.rs | C21 | typing_in_the_rename_field_never_reaches_the_model |
| M6 | Description row under the head: "Add a description", click to edit, Enter saves, Esc cancels. | x:cdesc | done; app adds "Let Claude write it" | UI/chat/window/about.rs |  | a_description_with_newlines_shows_on_one_line |
| M7 | Close button on a chat (only with 2+ chats), no confirm, chat keeps running, u reopens. | x:.ccls | part?: close_chat exists; button rule and undo not checked | UI/state/chats.rs | P14 | U: close then u |
| M8 | Empty chat shows the mark and "What are we working on?", placeholder "How can I help you today?". | x:What are we working on | part: heading done; placeholder and mark not checked | UI/chat/window/body.rs |  | F: new chat shot |
| M9 | First send glides the composer to the bottom in 420 ms. | x:420 | missing: no such tween found | UI/chat/composer.rs |  | U: tween from centre to bottom |
| M10 | The list follows new text only within 40 px of the end; your own send always scrolls. | x:follow | done | UI/chat/window/body.rs |  | a_chat_follows_only_within_forty_px_of_the_end |
| M11 | Working mark animates while a turn runs and settles when done. | x:workPose | done; pose timing not checked | TH/mark.rs, UI/chat/live.rs |  | F: mark frames |
| M12 | Replies use Source Serif 4 16.5 px, UI text DM Sans. | x:Source Serif | differs: app uses Geist (see Open calls) | TH/tokens.rs |  | F: reply shot |
| M13 | Warm grays: neutrals tinted toward brick and cream. | x:warmGray | done per commit "warm greys"; values not compared | TH/tokens.rs |  | F: canvas shot |
| M14 | Hover row under your message (shifted -28 px): retry, edit, copy, branch. | x:.mact | part: retry, edit, copy; no branch button | UI/chat/window/actions.rs |  | hover_shows_retry_and_the_new_attempt_flips_back_with_its_pill |
| M15 | Copy swaps to a check for 1.2 s. | x:copied | done; duration not checked | UI/chat/window/actions.rs |  | copied_swaps_only_the_copy_glyph_for_the_tick |
| M16 | Edit opens in place (Enter save, Esc cancel); on the last ask makes a new attempt; on an older one says "would branch from here". | x:would branch from here | part: in-place edit and attempts done; older-message wording not found | UI/app/workbench/attempts.rs |  | U: edit of an older message |
| M17 | Retry keeps both attempts. | x:attNew | done | UI/derive/attempts.rs |  | a_flip_moves_the_selection_and_the_next_prompt_to_the_shown_attempt |
| M18 | Version switcher left of your message: < n/N >, "ran tools" icon; switching blocked while a turn runs. | x:.batt | part: pill and block done; ran-tools icon not found | UI/chat/window/actions.rs |  | a_flip_is_refused_while_the_windows_turn_runs |
| M19 | Branch button on your message opens a new version in place: empty box "New message: the current one is kept", counter already N/N, Send/Cancel. | x:New message: the current one is kept | missing | UI/chat/window/actions.rs | P11 | G: button, box, cancel leaves no attempt |
| M20 | A docked branch shows on the switcher with a green branch icon; choosing it shows its text and read-only replies in place; sending goes to the chat's own line. | x:.vclone | missing | UI/derive/attempts.rs | P9 | U: derived items for a docked version |
| M21 | Dragging the version counter out (6 px+) makes that version its own branch tile; ghost box; over own window or Esc cancels. | x:attOut | missing | UI/app/workbench/attempts.rs | P10, C23 | U: drag outcome by drop point |
| M22 | Ctrl+drag your message opens that version as a branch tile. | x:verOut | missing | UI/app/workbench/held.rs | P10, C23 | U: ctrl-drag calls promote |
| M23 | Ctrl+drag a reply makes a note View of it and hides the reply. | x:verOut | missing | UI/app/workbench/held.rs | P7, V24 | U: two calls, one undo |
| M24 | Reply hover row: copy, hide, edit; no branch button. | x:.ract | missing: hover actions only under your message | UI/chat/window/actions.rs |  | G: row on reply hover |
| M25 | Hide turns a reply into a 2 px line (16 px hit, stacked 7 px apart); click opens it. | x:.rfold | missing | UI/derive/items.rs | P7, M24 | U: derived item; G: click opens |
| M26 | Edit on a reply changes only what is shown (Enter save, Esc); a mark after the last word toggles the original; "Claude still has the original". | x:.rmark | missing | UI/chat/window/body.rs | P8, M24 | U: toggle shows original |
| M27 | Attached files are listed above your bubble. | x:.bfiles | part?: attachments drawn; position not checked | UI/chat/window/body.rs |  | F: sent message with 2 files |
| M28 | Running tool rows show a spinner and ticking seconds. | x:spin | part?: tool rows and timing exist; live tick not checked | UI/derive/items.rs tool_row |  | U: row time while running |
| M29 | Reads and searches fold to "Read N files · M search"; edits to "Edited N files +a -d", one entry per file. | x:Edited | done | UI/derive/items.rs tool_group |  | F: existing fold fixtures; U: two edits of one file count once |
| M30 | A command has its own $ row; a failed one opens its output by itself. | x:failed | part?: command rows exist; auto-open not checked | UI/derive/items.rs |  | U: failed command item is open |
| M31 | Minimise tools (global, remembered): finished tools become a wrench after the previous sentence with summed time and a check or cross; 220/240 ms. | x:setAllMin | done; motion not checked | UI/derive/items.rs |  | minimised_tools_leave_one_chip_per_reply_and_keep_running_ones |
| M32 | A multi-item group opens a 300 px panel on the chat's left edge, Esc closes; edit groups open their diffs instead. | x:.tpanel | part?: not searched as a panel; rows expand in place | UI/chat/window/body.rs |  | G: open and Esc |
| M33 | Permission card "Claude wants to run/edit/create X" with keys y, a, n, d. | x:askEdit | done | UI/chat/items.rs perm_preview, state/keys.rs |  | a_decision_click_answers_while_the_composer_has_the_focus |
| M34 | Card counts down "times out in Ns", red at 10 s or less. | x:times out in | missing on canvas: countdown found only in Hub Waiting | UI/chat/items.rs |  | U: label at 11 s and 10 s |
| M35 | Card shows the first 9 lines of the diff, then "... N more lines". | x:more line | part: preview exists; 9-line cap not checked | UI/chat/items.rs perm_preview |  | U: 20-line diff |
| M36 | r = deny and tell Claude why: textarea, Enter sends, Esc back (commands only). | x:tell Claude why | missing | UI/chat/items.rs | P18 | U: r, type, Enter sends message |
| M37 | After a decision: cross row "denied / deferred / timed out / denied with a reply" plus you: "text". | x:denied with a reply | part: rejected rows exist; reply wording missing | UI/derive/items.rs rejected | M36 | U: item per outcome |
| M38 | Question card: 1-9 or click answers, becomes "You chose: X". | x:askChoice | part: question modal with keys; inline card and "You chose" not found | UI/state/keys.rs |  | U: answered question leaves a row |
| M39 | Failed turn row "Failed · API overloaded (529) · Retry". | x:.terr | done | UI/chat/items.rs, derive/items.rs failure_text |  | a_stopped_turn_keeps_its_reply_and_a_failed_one_is_a_quiet_row |
| M40 | Stop marks unfinished tools with a square "not run". | x:not run | part?: was_cancelled exists; mark not checked | UI/derive/items.rs |  | U: cancelled turn tool mark |
| M41 | Progress card: ring, n/m, current step, "All done" or "Paused · picks up next turn", expands. | x:planRender | part: card and states exist; paused wording not checked | UI/derive/items.rs plan_steps |  | the_plan_card_pins_to_a_progress_view_and_its_note_shows_it |
| M42 | Pin to View hides the card while pinned (tab "progress n/m"); Dismiss leaves a "Progress · ..." line that brings it back. | x:Dismiss | part: pin done; hide, dismiss and line missing or unverified | UI/chat/items.rs, views/mod.rs add_progress |  | progress_tab_merges_plan_and_own_items_and_names_itself_done_of_total |
| M43 | Subagent strip on the top edge: "N agents · M running", eyes, step segments. | x:.cagents | done | UI/chat/window/strip.rs |  | a_chat_with_no_agent_has_no_strip |
| M44 | Strip opens a panel (280 px max, upward; downward when expanded) with tabs, model and effort, last 3 tool calls, "clear finished", Esc; camera pans and returns; read only. | x:agToggle | done; 280 px and 3 calls not checked | UI/chat/agents.rs, app/workbench/agents.rs |  | close_shuts_one_open_strip_and_says_whether_it_did |
| M45 | Left edge radial: Views (top) and btw history with count badges; 28 px zone, opens after 90 ms, closes 200 ms after leaving; hidden when folded, expanded or panel open; branches too. | x:mkRing | done | UI/popups/radial.rs |  | a_zone_opens_its_fan_after_90_ms_of_rest |
| M46 | No right radial and no branch handle. | x:.radial[data-side="r"] | differs: app has a right fan (New branch, hide/show children) | UI/popups/radial.rs | M19 | U: no right zone |
| M47 | btw panel: from + > btw, 300 px left of the chat (inside when expanded), up to 80% height, box 3 lines to 180 px; Enter asks, Esc closes; streamed answer; not added to chat. | x:side-q | part: panel done; stays shut when expanded | UI/btw/mod.rs |  | the_btw_panel_and_the_views_list_take_turns_and_the_panel_has_two_modes |
| M48 | History newest first (bold question, answer line, age); click expands; Pin as note, Turn into branch, Delete (undoable); "-> branch" tag jumps. | x:openSide | done | UI/btw/mod.rs |  | a_btw_turns_into_a_branch_once_then_jumps_to_it |
| M49 | Empty text "No btw yet in this chat. + > btw asks one on the side."; camera pans if the panel is cut off. | x:No btw yet | part?: empty text exists; wording and pan not checked | UI/btw/mod.rs empty_text |  | U: text; camera shift |
| M50 | A branch tile is a full chat window (tint #221D1C, own composer, mode pill, fold, no delete button). | x:makeBwin | part: full window done; app can close a branch, page hides delete | UI/canvas/branches.rs | C23 | F: branch tile shot |
| M51 | The branch point chip jumps to the source message and flashes it. | x:jumpToMsg | part?: no jump/flash code found | UI/app/workbench/clicks.rs |  | U: camera and flash target |
| M52 | Folding a branch in a section docks it onto the version switcher (undoable); unfold restores the tile. | x:foldB | missing | UI/app/workbench/mod.rs | P9, C23 | U: fold then undo |
| M53 | Branches of branches are first class. | x:delBranch | done | UI/canvas/branches.rs |  | a_branch_drag_carries_its_sub_branch_and_its_view |
| M54 | A branch's context meter counts inherited + own, with a tooltip. | x:cctx | part?: meter exists; branch tooltip not checked | D/features/context.rs |  | S: branch context includes parent |
| M55 | "also edited in X" on edit rows and a warning triangle on the branch; warn only. | x:.bw-warn | missing | UI/derive/items.rs |  | U: two windows editing one file |
| M56 | Mode pill in the header cycles modes with a swap animation, on branches too. | x:perm-mode | part: cycle done; animation not checked | UI/chat/mode.rs | P16 | mode_pill_colours_match_the_artifact |
| M57 | Composer mode letter N / I / R. | x:mode letter | part?: mode tag exists; R not checked | TH/components/mode_pill.rs |  | F: composer shot |
| M58 | + menu: Upload a file, Add an image, New note, btw. | x:New note | done | UI/app/ui_state.rs, chat/composer.rs |  | the_plus_menu_has_four_rows_new_note_is_linked_and_btw_opens_the_panel |
| M59 | Attachment chips with remove; pasted images attach. | x:paste | done | UI/chat/attach.rs |  | chips_ride_the_next_send_and_come_back_when_it_fails |
| M60 | Files dropped on a chat show an overlay and attach. | x:dragover | missing: no external-path drop in chat | UI/chat/attach.rs |  | G: drop two files |
| M61 | Context popup: meter button, warns at 75% "auto-compact soon", reserve 33k, rows biggest first and expandable, hover lights segment and row, Esc or outside closes. | x:ctxOpen | part: popup and rows done; warn text and hover link not found | UI/derive/format.rs, chat/window |  | a_context_answer_with_nothing_dropped_is_unchanged |
| M62 | Model picker (ctrl+m; 4 models, 5 efforts, two columns, j k h l Enter Esc). | x:openModels | done | UI/app/ui_state.rs, chat/composer.rs |  | the_model_picker_opens_by_click_and_key_and_owns_the_keys |
| M63 | After a model change show "Next message re-reads the chat (cache reset)" until the next send. | x:cache reset | missing | UI/chat/composer.rs |  | U: cue set and cleared |
| M64 | / list: prefix then substring, matched letters lit, arrows, Enter, Tab, Esc; native clear, model, effort, plan, context, usage plus pass-through commands. | x:sugUpdate | done; usage and order not checked | UI/chat/slash.rs |  | a_query_is_a_leading_slash_word_before_the_caret |
| M65 | Terminal-only commands answer "/x is not supported in Clerse (it only works in the terminal)". | x:is not supported in Clerse | done | UI/chat/slash.rs |  | enter_on_a_whole_command_runs_natives_explains_terminal_only_and_sends_the_rest |
| M66 | @ list of project files. | x:sugUpdate | done | UI/chat/mention.rs |  | G: @ lists files, Enter inserts |
| M67 | Textarea max 110 px; Enter sends, Shift+Enter newline, Esc blurs or closes popups. | x:Shift | part: keys done; 110 px not checked | TH/components/composer.rs |  | a_decision_click_answers_while_the_composer_has_the_focus |
| M68 | Up/Down walk this chat's sent messages and restore the draft. | x:sent history | missing | UI/chat/composer.rs |  | U: up, up, down returns draft |
| M69 | Send button becomes Stop while busy; ctrl+c stops (not with a selection); Esc never stops. | x:ctrl | part: stop and ctrl-c done; selection rule not checked | UI/state/keys.rs |  | a_stopped_turn_returns_the_held_text_unsent |
| M70 | Enter while busy adds to a Queue tray (edit, x; later sends append; 3 shown "+N more"); sent at turn end with a 380 ms slide; stop or failure puts text back; Up in empty box edits. | x:queueAdd | part: tray and return-on-stop done; +N more, slide, Up not found | UI/chat/queue.rs |  | disconnect_returns_queued_prompt_and_it_never_auto_sends |
| M71 | Unsent drafts are kept per chat. | x:draft | done | UI/state/send.rs |  | each_window_keeps_its_own_draft |
| M72 | /clear: messages fade and lift 260 ms (18 ms stagger), lines retract 700 ms, composer moves 600 ms. | x:clearSoft | missing: app shows a divider | UI/chat/window/body.rs | P15 | U: tween schedule |

## V · Views

| id | behaviour | UX source | app | app anchor | needs | proof |
|---|---|---|---|---|---|---|
| V1 | Each View is its own card holding one item; same kind+title reuses; a newer edit of a file replaces its diff. | x:vwOwn | differs: tabbed View windows | UI/viewer/mod.rs | P2 | U: two edits, one card |
| V2 | One Views window per chat, a section column, header "name · n" with + and fold. | x:.vpanel | missing | UI/viewer/panel.rs (new) | V1, C23, P4 | F: window with 2 cards |
| V3 | Cards tile inside the Views window (min 170x120, gap 8; a new card splits the largest along its longer side, side by side if w >= h*1.15). | x:cardRects | missing | UI/viewer/panel.rs | V2 | U: rects for 3 cards |
| V4 | Views window + menu: Note, Image, File. | x:Note, Image | missing | TH/components/menu.rs | V2, P6 | G: menu makes a card |
| V5 | Fold the Views window (undoable, persisted). | x:foldViews | missing | UI/viewer/panel.rs | V2, P1 | U: fold and undo |
| V6 | Views window and card names rename by double-click. | x:inlineEdit | part: View rename exists; window name missing | UI/app/rename.rs | V2, P1 | double_clicking_a_viewer_title_renames_it |
| V7 | Add lives on the rail: a drawer (0.28 s in, 0.18 s out) with Chat and View only; View opens an empty Views window, or flashes the existing one; Chat makes a new section. | x:rl-new | differs: rail has New; drawer contents not the same | UI/app/chrome.rs | V2, P4 | U: second View flashes, no new window |
| V8 | Dragging a card by its header (5 px+) inside the window shows a landing box and reorders the tree. | x:.vghost | missing | UI/viewer/drag.rs | V3 | U: drop target per pointer |
| V9 | Dropping a card outside the section makes it loose (unlinked, min 420x300); undo "pull View out". | x:.vcard | part: torn-off tab becomes a window | UI/views/mod.rs | V3, P3 | dragging_a_viewer_tab_moves_it_and_tidy_puts_it_back |
| V10 | A loose card dropped on the Views window tiles again (undo "tile View"); elsewhere it just moves. | x:tile View | missing | UI/viewer/drag.rs | V9 | U: drop on window vs canvas |
| V11 | A loose card has chain and close only (no minimise, no add). | x:.vcard | missing | TH/components/views_panel.rs | V9 | F: loose card header |
| V12 | The Views window tab drags to another side of the section like a branch tile. | x:.vghost.note | missing | UI/canvas/drag.rs | V2, C34 | U: drop side |
| V13 | Click on a tool row opens its View: edit gives diff card(s), file or command gives a card; nothing opens by itself. | x:vwAdd | part: tool click opens a tabbed View | UI/views/mod.rs open_tool | V1 | U: click, one card; turn end, none |
| V14 | A free View is 460 x min(max(320, chat h), 460), new ones staggered 28 px top right; resize min 300x220. | x:460 | part?: sizes and resize exist; numbers not compared | UI/canvas/sizes.rs |  | a_views_corner_resizes_it_and_a_double_click_resets_it |
| V15 | Close is undoable with u and the View stays listed as closed. | x:vwGone | done | UI/viewer/mod.rs |  | a_chips_x_closes_its_tab_and_u_puts_it_back |
| V16 | A minimised card leaves the window; the Views list brings it back; all minimised hides the window. | x:.vmin | differs: minimised View folds to tab + restore | UI/derive/windows.rs | V2 | a_minimised_view_is_its_tab_with_restore_and_close |
| V17 | File card: line numbers, Rust and Markdown highlighting. | x:vwMake | part: file view exists; highlighting not found | TH/components/content.rs |  | F: .rs file card |
| V18 | Image card: checker backdrop, caption w x h, Replace. | x:checker | part: image view done; Replace and caption not checked | TH/components/image_view.rs |  | an_image_tab_draws_its_picture_from_the_bytes_it_holds |
| V19 | Empty image/file card shows "Drop a file / Drop an image" + Choose. | x:Drop an image | missing | TH/components/image_view.rs | P6 | G: choose fills it |
| V20 | Files dropped on a card replace an image or empty card. | x:dataTransfer | missing | UI/views/mod.rs | V19 | G: drop replaces |
| V21 | Diff card: path header, new-file badge, +a -d, "n of m" hunks, failed and rejected banners, "... n unchanged lines". | x:vwDiff | part: diff and banners exist; badge, hunk count, unchanged line not checked | TH/components/diff.rs |  | F: two-hunk diff |
| V22 | Diff is side by side at 480 px or wider, else stacked; widens to 720 when untiled. | x:narrow | missing: no side-by-side | TH/components/diff.rs | V21 | U: layout at 479 and 480 |
| V23 | Output card with highlighted $ command line. | x:vwMake | part?: Output kind exists; highlight not checked | UI/viewer/mod.rs |  | F: output card |
| V24 | Note card: editable, name = first line (28 chars), grows with text, saved and undoable. | x:textarea | part: editor and save done; auto name and grow not checked | UI/views/mod.rs, viewer/note.rs |  | a_new_note_before_the_canvas_loaded_is_focused_and_placed_later |
| V25 | Progress card shows the live plan. | x:progress | done | UI/viewer/mod.rs |  | progress_is_one_tab_per_chat_with_own_items_in_its_text |
| V26 | List card and empty card kinds. | x:vwMake | missing: ViewKind has no list or empty | P/records.rs ViewKind | P2 | U: kinds round trip |
| V27 | Double-click header of a tiled card renames it; a free View maximises. | x:dblclick | part?: maximise for Views not found | UI/views/mod.rs |  | G: double-click |
| V28 | The chain button is shown but inert (linking off). | x:LINKING_ON | differs: app links Views | UI/viewer/mod.rs toggle_link |  | U: click changes nothing |
| V29 | Composer chip "View n · ~Xk" sends new or changed linked cards only; cards opened from own replies are never sent. | x:vwSent | part: chips exist; count label and own-reply rule not checked | UI/chat/composer.rs | V28 | a_view_draws_its_tabs_and_a_chip_shows_one |
| V30 | Context popup has a "View (linked)" row. | x:View (linked) | part?: not found by string | D/features/context.rs |  | S: context items include the View |
| V31 | Views list: 300 px left of the chat, rows name + open/minimised/hidden/closed, click reveals or reopens, Esc closes. | x:.vlib | done; 300 px not checked | UI/popups/views_list.rs |  | the_views_list_shows_the_views_made_in_the_window_in_any_state |
| V32 | Empty "No Views yet in this chat."; a branch has its own list. | x:No Views yet | part?: per-window list done; wording not checked | UI/popups/views_list.rs |  | the_views_list_follows_where_a_view_was_made_not_its_link |

## S · Settings, Hub, sidebar, menus, popups

| id | behaviour | UX source | app | app anchor | needs | proof |
|---|---|---|---|---|---|---|
| S1 | Rail 64 px: logo (Hub), "clerse", Add, ? keys, Waiting, house, gear. | x:rl-new | done; width not checked | UI/app/chrome.rs RailAction |  | clicks_map_to_the_same_actions_as_keys |
| S2 | Waiting badge = pending requests + waiting chats, hidden at 0. | x:badge | part?: badge sum not checked | UI/app/chrome.rs |  | U: count 0 hides |
| S3 | Logo turns on return to the canvas (450 ms). | x:450 | part?: not searched | TH/mark.rs |  | U: tween |
| S4 | Canvas ? sheet lists Claude asks, Text box, Canvas, Everywhere keys. | x:CANVAS_KEYS | part: sheet done; rows must be updated with the new keys | UI/app/workbench/overlays.rs | C5 | keys_sheet_is_modal_over_canvas_and_btw |
| S5 | Launch splash: at least the first eye cycle + 1.25 s, ends at rest, click or key skips, 350 ms fade. | x:restAfter | done | UI/fixtures, app/workbench |  | splash_holds_after_the_launch_and_a_press_skips_it |
| S6 | After the splash the app shows Hub home. | x:splash | done | UI/main.rs |  | with_no_projects_the_live_app_starts_on_the_hub_to_add_one |
| S7 | Hub/sheets cross-fade 170 ms in, 140 ms out; logo or Canvas row returns. | mj:170 | part?: not checked | UI/hub/view/shell.rs |  | U: tween |
| S8 | With no canvas: "No canvas yet: + New adds one". | mj:No canvas yet | part?: not searched | UI/hub/live/shell.rs |  | G: click Canvas row |
| S9 | Sidebar: + New, Recent, Archive(n), Collections (Inbox first, undeletable), Waiting with badge, Canvas, daemon line with counts. | mj:COLLECTIONS | done | UI/hub/view/sidebar.rs |  | a_click_on_archive_or_a_collection_changes_the_location |
| S10 | "New collection" inline field slides 0.28 s. | mj:New collection | part: field done; slide not checked | UI/hub/live/sidebar.rs |  | U: add collection |
| S11 | [ collapses the sidebar (280 ms), icons only under 960 px, hover label pill. | mj:toggleSb | done | UI/hub/live/sidebar.rs |  | bracket_and_the_chevron_collapse_the_sidebar_and_the_choice_is_saved |
| S12 | ctrl+h / ctrl+l focus sidebar / list. | mj:ctrl h | part?: not checked | UI/hub/live/keys.rs |  | U: focus moves |
| S13 | Columns Name, Collection, Chats, Last active, Status; hidden in order Chats, Collection, Status, Last. | mj:tableFit | done | UI/hub/view/table.rs |  | hub_columns_hide_chats_collection_status_then_last_active |
| S14 | Recent groups Today / This week / Earlier. | mj:whenGroup | done | UI/hub/live/when.rs |  | U: three group boundaries (no named test found) |
| S15 | Row status pill waiting / writing with timers. | mj:tickPills | done | UI/hub/live/parts.rs |  | the_tick_runs_while_a_shown_pill_or_countdown_moves |
| S16 | Agent mark leads each row; selected row shows the others. | mj:cm-agx | part?: not checked (Claude only in v0) | UI/hub/view/table.rs |  | F: row shot |
| S17 | Click selects, click again opens. | mj:picked | part?: not checked | UI/hub/live/home.rs |  | U: two clicks |
| S18 | / or search filters the list. | mj:searchHint | done | UI/hub/live/keys.rs |  | the_filter_keeps_canvases_whose_name_holds_its_text |
| S19 | Empty states: "No canvases yet / Open a folder to start your first chat.", "Nothing archived", "No canvases in X / Select canvases in Recent with space and move them here.", "No canvases match". | mj:Nothing archived | part?: strings not compared | UI/hub/view/home.rs |  | U: four states |
| S20 | j k, Enter, space mark, v range, x cut, p paste, Esc clears. | mj:HUB_KEYS | done | UI/hub/live/marks.rs |  | a_marked_row_keeps_the_pill_under_the_cursor_and_a_cut_row_fades |
| S21 | d d archives; a running chat refuses "Chat is running, can't archive". | mj:archiveMany | done; message not compared | UI/hub/live/keys.rs |  | a_held_d_in_the_hub_does_not_archive_row_after_row |
| S22 | Hub undo u / ctrl+r, 60 steps, with toast. | mj:hubPush | done; depth not checked | UI/undo.rs |  | hub_actions_carry_their_undo_and_u_ctrl_r_ask_the_stack |
| S23 | On a collection: p paste, d d delete (canvases to Inbox), << >> reorder. | mj:moveColl | part?: collection.move exists; keys not checked | UI/hub/live/sidebar.rs |  | U: >> swaps order |
| S24 | Drag rows onto a collection. | mj:drag | done | UI/hub/live/drag.rs |  | a_row_dragged_onto_a_collection_sends_one_move_and_onto_recent_none |
| S25 | Toast 2.2 s and status line "loc · n of m · marked/cut". | mj:2200 | part?: toast exists; timing and line not checked | UI/hub/view/shell.rs |  | U: text |
| S26 | + New opens the system folder picker; a folder already open says "Already a canvas in X, opening it". | mj:Already a canvas | done | UI/hub/picker.rs |  | new_picks_a_folder_adds_it_and_an_existing_canvas_opens_after_the_toast |
| S27 | Waiting sheet: list, selected request open in place (0.38 s), shows "canvas / chat", countdown (red under 60) with drain bar. | mj:makeWaiting | done; motion not checked | UI/hub/live/waiting.rs |  | the_bar_drains_on_from_each_new_scene |
| S28 | Request kinds cmd / path / url / script with shell highlighting; e shows all lines (cap 160 px), c copies. | mj:wtHl | part: copy done; highlighting and cap not checked | UI/hub/view/waiting.rs |  | c_and_the_copy_button_put_the_request_on_the_clipboard |
| S29 | y allow once, a always allow tool here, n deny, N deny with reason, Enter open thread, j k. | mj:INBOX_KEYS | part: y a n done; N reason not found | UI/hub/live/waiting.rs | P18 | an_always_allow_answer_makes_a_rule_the_hub_lists_removes_and_restores |
| S30 | An answered row collapses 0.52 s with a status line 3.2 s; timeout "Timed out, denied"; empty "Nothing waiting". | mj:Nothing waiting | part?: collapse exists; texts not compared | UI/hub/live/waiting.rs |  | a_timeout_over_waiting_is_said |
| S31 | Settings sections Daemon, Permissions, Usage, Cost; no Appearance; l/Enter in, Esc back; narrow under 900. | mj:SET_NAV | done | UI/hub/view/settings.rs |  | the_sheet_reopens_on_the_last_section_and_the_daemon_card_on_daemon |
| S32 | Daemon page rows Status, Canvases and chats, Socket, Data. | mj:Canvases and chats | part?: page exists; rows not compared | UI/hub/view/settings.rs |  | F: daemon page |
| S33 | Permissions page: timeout slider 10-120 step 5 (h/l), timeout action. | mj:WHEN | done | UI/hub/live/settings.rs |  | the_timeout_steps_by_five_inside_10_to_120_and_shows_a_value_outside_as_it_is |
| S34 | Always-allowed list, d d removes with toast "X in Y asks again. u undoes", note "Covers the whole tool in that canvas." | mj:asks again | done | UI/hub/live/settings.rs |  | d_d_removes_a_rule_with_its_undo_and_toast_and_u_asks_the_hub_stack |
| S35 | Usage page per provider with "updated N ago", bars, foldable groups (j k, Enter, h l); empty "No report yet. Usage appears after your first chat." | mj:USAGE | part: Claude page and fold done; other providers none | UI/hub/live/settings.rs | P23 | the_usage_header_folds_by_keys_and_click_and_summarises_when_shut |
| S36 | Cost page: 30-day total, per harness bars, three token tiles, stacked daily chart, hover tooltip. | mj:cSum | done | UI/hub/view/settings.rs |  | the_cost_page_measures_pills_and_hover_tooltip_match_the_spec |
| S37 | "Where it went" toggles Canvas / Section / Model (c), top 5 + Other; empty "No cost yet..." | mj:Where it went | part?: report has all three; toggle not checked | UI/hub/live/settings.rs |  | U: c cycles |
| S38 | Settings ? sheet. | mj:SETTINGS_KEYS | done | UI/hub/live/settings.rs |  | opening_settings_closes_the_lists_keys_sheet_and_field |

## Open UX calls

| # | ambiguity | recommended decision |
|---|---|---|
| 1 | Rename limit: code says 80, the page's guide text says 32. | 80. |
| 2 | Chain button is visible but linking is off (`LINKING_ON`), yet Views opened from a chat are still "linked" and sent with messages. | Keep the daemon's link data, make the button inert (V28). |
| 3 | Right radial and branch handle are hidden by CSS; JS and key docs still describe New branch and hide-all-children. | Drop them once the branch button exists (M19, M46). |
| 4 | Branch delete button is hidden, so a section has no mouse way to delete a branch. | Keep the app's close-branch (with undo) until the owner asks. |
| 5 | Page modes are auto/plan/bypass; the app and owner's earlier call have Ask too. | Keep Ask/Auto/Plan/Bypass; Ask stays the default. |
| 6 | Reply font is Source Serif 4 and UI DM Sans; app design rules use Geist. | Ask the owner at the next review; keep Geist meanwhile. |
| 7 | A hidden reply can be reopened but hiding has no visible undo. | Put hide on the `u` stack. |
| 8 | Folding a branch docks it (no chip in the section), so two meanings of "fold". | Chat windows fold to a strip; section branches dock. |
| 9 | Codex and Antigravity rows appear in Usage and Cost. | Claude only in v0; hide empty providers. |
| 10 | The guide mentions branch and message-pick keys (f, b, j/k) that the page script does not all bind. | Keys are a separate track: keep the app's current keys, add only those this list names. |
| 11 | Page removes Section and Tidy; app has both. | Remove the buttons with the section layout; keep `relax`. |

## Not ported (preview-only, no row)

Page Fullscreen button (`.pfs`), sample-data tag (`.psample`), the whole demo player (`ux-demo.js`, `ux-demo.css`: scripted 9-step presentation with fan, Codex branch, Keep, banners), Looks demo bar (`.lkbar`), Run demo / Reset / Before-After switch and the `before.html` iframe, Blank/Demo/Prefilled workspace toggle (`#wsnav`), design chips (`#nx-chips`), "demo ..." trigger phrases, Animation tab, Guide text, scripted `viewsDemo`/`radialDemo`/`branchDemo`/`agentDemo`, mock folder dialog (app uses the system picker), mock data (`USAGE`, `CDAYS`, `WT_FIX`), "Sample image" menu item.

## Counts

| lane | done | part | part? | missing | differs | total |
|---|---|---|---|---|---|---|
| P | 8 | 4 | 3 | 7 | 2 | 24 |
| C | 7 | 11 | 5 | 12 | 3 | 38 |
| M | 23 | 18 | 12 | 17 | 2 | 72 |
| V | 3 | 8 | 5 | 12 | 4 | 32 |
| S | 20 | 5 | 13 | 0 | 0 | 38 |
| all | 61 | 46 | 38 | 48 | 11 | 204 |
