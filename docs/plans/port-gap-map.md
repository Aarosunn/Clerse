# Gap map: artifact live page vs Rust app (2026-12-08, read-only)

> Input to `docs/plans/port-run.md`. Written from reading only (no builds); rows marked "unverified" need a check.
> Process notes in section E ("hands-on per CLAUDE.md") are overridden by the owner's 2026-12-08 run rules.

Legend: status = done / partial / missing / differs. Size: S <1h agent, M 1-3h, L 3h+ (or several batches).
Paths: UI = crates/clerse-ui/src, TH = crates/clerse-theme/src, D = crates/clerse-daemon/src, P = crates/clerse-protocol/src.
Artifact anchors: index.html (IX) function/const names, menu.js (MJ) function names.
Not verified by running anything (read-only). "unverified" marks things I did not open.

## 0. Baseline facts
- Rust app is far along on the CANVAS and still on the OLD Hub. The Hub is the biggest rewrite; the canvas needs mostly new interactions.
- Canvas layout is DERIVED from the daemon DB (canvas/layout.rs rows = chats), with stored overrides only (canvas/placement.rs, `canvas.set`, WindowKind::Chat/Branch/View). Free chat drag/resize fits this: no protocol change.
- 673 tests pass, 2 ignored (docs/status/PROGRESS.md). Test tiers: see section C.

## A. Per-area table

### Hub (UI/hub/{live,view,model}, MJ)
| Area | Rust status + evidence | Artifact shows | Backend | Size |
|---|---|---|---|---|
| Sidebar Recent/Archive/collections | DIFFERS. `HomeView` = All/Starred/Archive/Trash (hub/live/mod.rs:96), sidebar "Workspaces" header (hub/live/home.rs:159). No Inbox default, no collection rows with counts/order | MJ `NAV` (Recent, Archive n), `COLLECTIONS` (Inbox first), `sidebar`, `addCollection`, `delColl`, `moveColl`, `sbItems` | Collections are only a free-text `Project.collection` (P/records.rs:43). Needs a collection store: empty collections, order (<< >>), "Inbox" default, delete = move to Inbox. Settings keys or new table + RPC | M UI + M daemon |
| List (5 cols Name/Collection/Chats/Last active/Status, today/week/earlier groups) | PARTIAL. Same 5 column names exist (home.rs:254), plus cards/chips/details that the slim plan cuts | MJ `homeScreen`, `rows`, `tableHead`, `tableFit`, `whenGroup`, `cell`, `wsRow`; one agent mark per row (`agentIcon`) | none (counts/last-active from node.list) | M |
| Yazi marking: space / v / x / p / dd, j k, drag onto collection | MISSING. No marks/cut state anywhere in hub/ (grep). Rust has `*` star, `z` archive, `m` collection text field, `d d` = trash (live/keys.rs:94-132) | MJ `picked`, `targets`, `moveTo`, `paste`, `archiveMany`, `twice`, `step`, HUB_KEYS; archive refuses running/waiting chat | none new; reuse `project.update state/collection` | L |
| Search filter | PARTIAL: `/` filter exists (keys.rs:70); also has palette (hub/live/palette.rs, view/palette.rs) which the artifact removed ("ctrl k and : open nothing") | MJ `searchHint`, `S.search`; plain filter only | none | S (delete palette = M, slim C4) |
| Waiting list | PARTIAL/DIFFERS. Inbox screen with kind chips + decided rows (hub/live/inbox.rs, hub/view/inbox.rs). Artifact: one list, selected request open in place, countdown bars, `?` keys sheet, copy request, shell highlight | MJ `makeWaiting`, `mountWaiting`, `wtFull`, `wtTool`, `wtHl`, `wtCopy`, `INBOX_KEYS`, `tickPills`, `emitPending` | `inbox.list` exists; timeouts exist (control/permissions.rs) | M |
| Daemon card + sidebar collapse | PARTIAL: daemon card exists (home.rs:187); icon-sidebar collapse exists (`sidebar_collapsed`) | MJ `.cm-daemon`, `toggleSb`, hover-label pill | none | S |
| Settings sheet | PARTIAL. Only Permissions page (hub/view/settings.rs "Permissions page", 443 lines; timeout, when, model row, tool_timeouts, toggles). Missing Daemon, Usage, Cost pages | MJ `SET_NAV` (Daemon, Permissions, Usage, Cost), `settingsSheet`, `USAGE`, `RULES`, `WHEN`, cost graph (`cSum`, `costHover`) | Always-allow rules today in memory only per daemon life (control/permissions.rs:37 `always`): list + remove + persist = new RPC (e.g. `permission.rules`/`.remove`). Cost: needs an aggregate of `total_cost_usd` per day/canvas/model (new RPC `usage.cost`). Usage: no CLI source known (see D) | M UI + M daemon (L if Usage real) |
| Hub undo/redo | DONE: `Action::Do`/`Undo`/`Redo`, `Model::act` (hub/live/mod.rs:262, UI/undo.rs). Needs re-pointing at new actions (archive, move, collection delete/reorder, rule remove) | MJ `hubPush`, undo stack | none | S |
| New canvas + folder picker | DONE (mostly): ctrl-o yazi (hub/picker.rs, `Action::PickFolder`), `project.add`. Artifact "New" opens FOLDER first then name; verify one canvas per folder in daemon (unverified: dedupe on path) | MJ `newCanvas`, `fdlgOpen`, `fdlgHtml` | maybe path dedupe in `project.add` | S |
| Archive semantics | MISSING: sending in an archived canvas restores it to Recent in old collection; open/read does not | MJ onSend hook at end ("canvas sent a message") | daemon: on turn.send, if project.state=archived -> active (+ event). Today `ItemState` has Trashed too (records.rs:26) | S-M |
| Cuts from old Hub | Still in Rust: Starred, Trash, Suggested cards, Organize screen (view/organize.rs), details panel, chips, Files/Columns refs, palette | Artifact has none of these | delete `starred`/`trashed_at` use, `HomeView::Starred/Trash`, organize | M (mostly deletions) |
| Fixtures merge (live-progress batch 21) | HELD: merge gallery + menu fixtures into one thing, with Hub/Settings trim (UI/fixtures/menu, TH/gallery) | n/a | n/a | M |

### Canvas basics
| Area | Rust | Artifact | Backend | Size |
|---|---|---|---|---|
| Camera pan/zoom/fit/glide | DONE: canvas/camera.rs, glide.rs, fit.rs, save (camera saved per project) | IX `applyCam`, `setZoom`, `zoomTo`, `camFit` | `canvas.get/set` exist | - |
| Workspace = own canvas | DONE: canvas per project (canvas/save.rs, placement.rs) | IX `resetAll`, workspace splash (`wsplash`) | exists | - |
| Sections/frames | PARTIAL. Section frames drawn per chat and refitted in derive (C9, `canvas::layout::row_fill`). Mover-precedence overlap push-down on chat/branch drop built (C10, `canvas::relax::relax`, `drag::with_pushes`, one `canvas.set` + one undo step). Not ported: 300 ms push glide (no window-glide path in `canvas/`, lands at once), branch-inside-chat `c.nudge`, relax after a section grows from a new branch or btw (follow-up). The bottom-bar "Section" button hides and shows every chat frame (C11: `Toggle::Sections`, `UiState.sections_hidden` / `Scene.sections_hidden`, `Scene::drawn_sections`; UI-only, no undo step, nothing sent; the artifact's status line has no Rust counterpart, so it is skipped; frames were never hit-tested in Rust, so hidden ones cannot be clicked either) | IX `secLoop`, `relax`, `hitPQ`, `union`, `fitChat`, "Section" button toggles frame visibility | none | M |
| Chat drag (moves its whole section), resize, reset size | MISSING for chats. Only Views drag (`win_drag`, workbench/mod.rs). `CHAT_W/H` = 511x773 (canvas/layout.rs:47) vs preview min(860,w-140) x min(900,h-200) | IX `drag(head,..)` ~2279-2287 + `UNDO.pushL("move chat")`, `.rs` handles (title "Drag to resize, double-click for the default size"), `homeSize`, `moveOwned`, `carried` | `canvas.set` WindowKind::Chat already accepted; w/h stored. No change | L (drag+section carry+overlap push+undo) split: drag S/M, resize M, reset S |
| Full screen (arrows) | DONE (C12, `canvas::expand`): a chat's arrows fill the canvas at 80 % (crumb 58 / bar 62 / sides 8, round its centre), the arrows again put the rect and camera back exactly; no `canvas.set`; head drag, reset, fold, Tidy refused; a resize drag ends it; selecting another chat puts it back first. Gaps: the artifact opens a left popup over the window's left side while expanded (`posSide`/`posPanel` `inside`), Rust keeps them shut; no key (the artifact has none either). Was: `Win` had no maximise (`WinEvent::Focus` = focus stage) | IX `#win-max` "Expand", `.cwin.maxed` (CSS 416-420, 1168), column 1000px, zoom 80%, hides Views+minimap, restore camera | none | M |
| Focus stage | DONE: `BarAction::Focus`, `scene.focus`, `dimmed` | IX `focusStage` | none | - |
| Minimap | PARTIAL: map + minimise dash exist (TH/components/frame.rs:546 `minimap_header_on`). Verify "Map +" folded tab and 170px narrow rule (unverified) | IX `drawMap`, `toggleMap`, `mapHidden` | none | S |
| Rail | DIFFERS. `RailAction` = Home, Canvas, New, Search, Inbox, Daemon, Settings (TH/components/rail.rs:16). Need: logo, Add, `?` keys, Waiting, Clerse, Settings; drop Search/Canvas/Daemon | IX `rail` (rl-logo, rl-new, rl-keys, rl-inbox, rl-home, rl-set) | none | S-M |
| Add menu | DIFFERS. `ADD_ROWS` = Chat, Note(disabled), Image, File, Progress (app/workbench/mod.rs:~87). Need Chat/Note/Image/File, Note editor working, View from menu starts unlinked at screen centre | IX `.pb-menu` rows (line 2060), `vwNewNote`, `vwImage`, `vwAdd` | none (View create exists) | M |
| Keys sheet `?` + trimmed keys | PARTIAL: `?` opens a help sheet (app/workbench/overlays.rs:240); many extra canvas keys remain (j/k, b, a, g...). Keyboard review is post-v0: only add the sheet content | IX `CANVAS_KEYS`, MJ `canvasKeys` | none | S |
| Dot trail, status tag "sample data" | dot stream exists (chat/stream.rs); sample tag is preview-only | n/a | none | - |

### Chat windows / composer / turns
| Area | Rust | Artifact | Backend | Size |
|---|---|---|---|---|
| Close / minimise / tabs | DONE: `Close`, `Park` (-), crumb switcher (app/switcher.rs), status dot | IX `closeChat`, `reopenChat`, `#win-min`, crumb `swOpen` | off-canvas flag exists (`chat.canvas`) | - |
| Chat title + description | PARTIAL: `Item::Description{by_agent}` exists, `chat.update`. **Daemon auto-writes** a first-sentence description on turn end (D/features/chat.rs:183 `agent_describe`, called turn.rs:1140) = contradicts tour | IX 5176-5250 (`editDesc`, `ASK`, "Let Claude write it") | REMOVE auto describe; add a way for Claude to set it on request (describe tool over `chat.describe`, `by: agent`) = ADR + PROTOCOL.md | M |
| Composer send/queue/history | DONE: chat/input.rs, chat/queue.rs, app/workbench/held.rs, Up/Down history | IX `send`, `queueAdd`, `queueHandoff`, `hist` | none | - |
| Model + effort | DONE: MODELS/EFFORTS (app/ui_state.rs:16-33), `TurnOptions` | IX `MODELS`, `EFFORTS`, `openModels`, `chooseModel`, `chooseEffort`, `cacheCue` (cache cue still "unanswered" in slim plan) | `--model` aliases UNVERIFIED for "fable" (ui_state.rs:17) | S (verify alias via real run) |
| Permission mode pill | DIFFERS. Ask+Plan only (P/records.rs:380-400 comment: auto/bypass unrepresentable, ADR 0006). Artifact has 3: `auto` (default, = Rust Ask), `plan`, `bypass` | IX `PMODES`, `setPerm`, `#perm-mode` | New ADR superseding 0006, enum variants, PROTOCOL.md, `cli_flag`, fix "nothing can skip the bridge" comment (D/drivers/claude/command.rs), approvals-off cue. Decide: 3 modes (artifact) or 4 (Ask/Plan/Auto/Bypass, owner memory) | M (hands-on, safety) |
| Attach / + menu | DIFFERS. `ATTACH` = "Attach a file", "Link open Views", "Side question" (ui_state.rs:36). Need Upload a file, Add an image, New note, btw; drop "Link open Views" | IX `#pop-plus` rows plus-file/image/note/side, `pickFile`, `addFiles`, `drawChips` | none | S |
| Image paste/drop | DONE for attach (chat/attach.rs, composer.rs paste) | IX `dragDepth`, `hasFiles` | `attachment.get` exists | - |
| @file mention | DONE (C22u): `chat/mention.rs` (the `@word` query, lit letters), `Kind::File` in `chat/slash.rs` (answers kept only for the typed letters), `Workbench::ask_files_soon` in `chat/composer.rs` (80 ms pause, then `project.files`), `Model::files_request` / `take_files_answer`; the text is sent as typed | IX `SUG_FILES`, `sugUpdate`, `sugPick` | daemon side: C22d `project.files` | done |
| Slash menu + natives | DONE (C20a daemon `chat.commands` / `chat_commands_updated`; C20b UI): `chat/slash.rs` (rows, rank, keys, `slashRun`), wiring in `chat/composer.rs` (`slash_*`), drawn by `Composer::suggest`; state keeps commands per chat root. Every native's target exists in Rust: `/plan` = ctrl-l (plan ↔ ask), `/model` + `/effort` = the composer's model picker (effort column), `/context` = the context panel, `/usage` = Hub Settings › Usage. `/clear` is DONE (C21u): `chat.clear` for the window, the "cleared" divider row (`Item::Cleared`, from `session_epoch` / `window_session_epoch`; `derive/windows.rs`) with `clerse-theme` `divider_row`, a `busy` refusal shown in the list box. DEVIATION from the artifact (`clearSoft` empties the window and detaches top-level branches): older messages stay visible above the divider (owner ruling, ADR 0015) so every branch keeps its line and "from turn N" label; owner taste call for the morning | IX `SLASH_NATIVE` (clear, model, effort, plan, context, usage), `SLASH_PASS`, `SLASH_NA`, `slashRun` | none (C21u done: no preview shot, the artifact empties the window instead) | - |
| Turns: tool rows, cancel, streaming, turn clock | DONE: chat/items.rs, derive/items.rs, ctrl-c (state/keys.rs:247), `turn.cancel`, `assistant_delta` | IX `runCmd`, `runGroup`, `turnClock`, `stopTurn`, `runError` (failed row w/ Retry) | none | - |
| Retry / edit attempts | DIFFERS. Old attempts stay as extra branch windows on canvas (derive/windows.rs:149-160, ADR 0005). Artifact: ONE message with "< n/N >" switcher, older attempts collapsed, "ran tools" mark | IX `attNew`, `attGo`, `attTake`, `editBubble` (CSS 1307) | data already keeps siblings (`resend_of`); maybe none. Note live-progress said "preview only until design review" | M |
| Permission cards + AskUserQuestion | DONE: card items + keys y a n d, question state (state/mod.rs:109-200), requests tests | IX `askEdit`, `askChoice`, `afterAsk`, `QUESTIONS` | exists (`control_request`) | - |
| Plan card / Progress tab | PARTIAL: plan items + `PlanNote`, `plan_updated`, ViewKind::Progress, `ProgressItem` own items. Verify merge of plan + own items in ONE tab (spec §4) | IX `planRender`, `planNote`, `planPinned`, `planAdd` | per-branch task list (live-progress item 2) open; deny-note item 1 open (branch worktree-agent-ad8ba..., unmerged) | S-M |
| Context meter | DONE: Composer::Full context rows, `context.usage` (D/features/context.rs) | IX `ctxMeter`, `ctxDraw`, `ctxOpen` | none | - |
| Subagent strip + directory (read only) | MISSING in UI. Daemon DROPS all events with `parent_tool_use_id` (D/drivers/claude/parser.rs:81) | IX 4637-4740 (`AGT`, `agDraw`, `agToggle`, `agTick`), 5253 `.cagents` strip + tabs; per agent: status, task, tool-call count, model+effort, steps, last 3 tool calls | NEW: parse subagent tool calls (parent_tool_use_id), model/effort, TaskCreate/Update inside subagent; new event + RPC; needs a REAL capture first (spec says verify). No SendMessage UI | L (blocked on fixture) |
| Full-screen tabs drop-down for agents | missing, depends on above | IX `.cwin.maxed > .cagents .ag-panel` | - | S after |

### Branches, btw, Views, radials
| Area | Rust | Artifact | Backend | Size |
|---|---|---|---|---|
| Branches (placement, lines, nudge, Tidy) | PARTIAL/DIFFERS. Row layout puts branches shifted right of parent (canvas/layout.rs doc), lines drawn (canvas/paint.rs, `LinkKind::Branch`). Artifact: "branches are chats", new branch top-left at parent bottom-right corner, nearest free corner, nudge moves fewest | IX `posBranches`, `BCORNER`, `nudge`, `bPin`, `branchFrom`, `jumpToBranch`; hover icon beside reply (`showHandle`, `BR_ICON`) (Rust equivalent unverified) | none (`branch.create`) | M |
| Branch = chat window (ring, slash, drag, resize) | PARTIAL (branch windows exist, share chat items; drag/resize missing as above) | IX `makeBwin` | none | in chat-drag batch |
| btw panel | DONE: aside.ask, panel from left edge, Pin to View (UI/btw/mod.rs:1-8) | IX `askSide`, `openSide`, `posSide` | exists | - |
| btw history as list in the panel | DIFFERS. Rust history = a View-like WINDOW (btw/mod.rs doc). Tour: a list in the btw panel (left popups, 300px, one at a time) | IX `btwDraw`, `hBranch`, `delBtw`, `hMode`, side-hist button | `aside.list/restore/branch/delete` exist | M |
| Views one window type + tabs | DONE: viewer/mod.rs, views/mod.rs, daemon views (D/features/views.rs), tear-off tabs (`drop_tab`) | IX `vwMake`, `vwAdd`, `vwDrop`, `vwTabOut`, `vwCloseTab` | exists | - |
| Link chain | PARTIAL: `Link(WinId)`, `LinkHover`, `linked_id`, linked Views in context (D) | IX `linkB`, `vwLink`, `closestChat`, `vwSig`, `seenBy` (chat holds seen sig) | check "send only changed tabs" matches (done run 7) | S verify |
| Tile / Tidy | DIFFERS. Rust has a Tile button + `g` (popups/views_list.rs:61, arrange.rs) and Tidy that leaves Views alone (arrange.rs:73). Tour: no Tile button; Tidy tiles Views beside chat (240px+ squares) | IX `tileViews`, `compact`, `vwSwapSlots`, `vwMaxToggle`, Tidy at 4567 | `canvas.set` | M |
| Views list (left popup) | PARTIAL: views_list.rs exists; verify 300px, one-popup-at-a-time | IX `libFill`, `openLib`, `toggleLib` | none | S |
| Hover radials | DIFFERS. Half-ring, 200ms, 28px zone (popups/radial.rs, 953 lines, TH/components/radial.rs). Tour: arc fan, two round buttons per side, no labels, 90ms | IX `ringDefs` (left: Views + btw history; right: New branch + Show/Hide all children), `mkRing`, `radials`, 90ms at 3228 | none | M-L (rewrite look) |
| Hide/show children | EXISTS (`X` key / right radial) restoring open/minimised states (verify) | IX `kidsHid`, `setKids`, `toggleKids`, `revealAll` | views state minimised/hidden exists | S |
| Canvas undo | PARTIAL/DONE: undo.rs covers close, delete, move, Tidy (canvas/save.rs). Verify tabs close, hide/show children, 60-step cap | IX `UNDO` (1967), `pushL` | none | S |
| Launch animation | DONE-ish: `Splash`/`SplashPhase` (chat/live.rs), mark.rs/mark_data.rs/motion.rs. Compare against artifact's latest spin (IX 1685-1950) unverified | IX launch (`wsplash`, mark spin, "working animation") | none | S verify |

## B. Backend changes the port needs (protocol / daemon)
1. Collections store (named, ordered, empty allowed, Inbox default, delete -> Inbox) + RPC; drop `starred`/Trashed from Hub use (P/records.rs Project). [Hub]
2. Archived canvas restores to Recent on `turn.send` (daemon). Guard: running/waiting chat cannot archive (UI or daemon).
3. Stop auto `agent_describe`; add agent-set-description path on request (ADR + PROTOCOL.md).
4. Permission modes Auto/Bypass: ADR superseding 0006, enum, `cli_flag`, UI cue. Decide 3 vs 4 modes first (section C of contradictions).
5. `slash_commands` from init -> protocol (event or RPC); `/clear` (new session, remove CLI transcript, retention window, migration + ADR).
6. `@file`: workspace file list RPC.
7. Always-allow rules: persist + `list` + `remove` RPC (Settings > Permissions).
8. Cost aggregate RPC for Settings > Cost (per day/canvas/model from `cost_usd`).
9. Subagents: parser keeps parent_tool_use_id events, new record/event, model+effort+steps per agent; needs a real capture (no fixture).
10. Open daemon items from live-progress, NOT merged: deny-note (migration 0017, branch worktree-agent-ad8ba5638b83ba6f3 97515f9) and per-branch task lists (244a110, owner sign-off). Unmerged worktree branches are tagged `archive/<name>`.
11. Maybe: retry/edit "n/N" needs nothing new if siblings via `resend_of` suffice (verify).
Not needed: chat drag/resize (canvas.set already stores chat x/y/w/h), full screen, tile, radials, minimap, rail, add menu.

## C. Contradictions: artifact vs V010-SPEC (spec's own rule: the 2026-12-07 tour section wins)
- Permission modes: artifact has `auto`/`plan`/`bypass` (default `auto` means "safe approved, risky ask" = today's Ask). Owner memory + slim plan say Ask/Plan/Auto/Bypass (4). HUMAN.md has "drop bypass" open. Needs one ruling before the ADR.
- Hub: V010-SPEC §9 still says Files/Columns removed, `dd` = Trash, Suggested cards, Organize, chips. Artifact + slim plan: Recent/Archive only, `dd` = archive, no star/Trash/Suggested/chips/palette. Tour section does not cover Hub; slim plan (owner decisions) wins, but §9 text is stale.
- Settings: spec says "Settings UI beyond what exists" is not v0.1. Artifact adds Usage (Claude Code, Antigravity, Codex mock numbers) and Cost (30-day graph). Slim plan lists Permissions/Daemon/Usage; Cost came 2026-12-07 (comment at MJ:560). Antigravity/Codex rows and per-row "other agents" marks (MJ `agentIcon`, `others`) conflict with "another model's agent is just another chat window" / Antigravity removed. Port Claude-only.
- Rail: spec "Search" gone; artifact has the page-level "Fullscreen" button and "sample data" tag = preview-only (spec: preview helpers never ship). Do not port.
- Add menu OK (no Progress). Rust still has Progress row + Tile button; spec says gone.
- Retry/edit switcher and ring demos were "preview only until design review" in live-progress; owner rule now says port what is designed. Not in V010-SPEC at all (spec "Kept as is: retry and edit attempts" - the old look). Confirm with owner.
- Chat default size: slim plan says min(860,..) x min(900,..) (preview), Rust 511x773; spec silent.
- Preview "post-v0" gate: spec §11 says `data-postv0` unconditional; no such attributes remain in index.html (0 hits). Harmless.
- Spec §7 hover radials "200 ms, half-ring" is superseded by tour (90 ms arc); artifact follows tour.

## D. Test infra gaps (free / real tiers, per CLAUDE.md)
Exists: clerse-fake-claude replay (D/bin), fixtures/claude (18 captures), tape record/replay crate + fixtures/tapes (5), derive/scene tests (UI/tests/derive_scene.rs 1532 lines), workbench gpui tests (app/workbench/tests, ~3.1k lines), Hub tests (hub/view/tests.rs, hub/live/tests), no_colour_literals, scripts/e2e-fake.sh, shot.sh.
Gaps:
- NO `CLERSE_REAL` anywhere, no `#[ignore]` real tests (only `measure_turn_overhead`, daemon/tests/daemon.rs:3361, fake-only). No cost ledger (no `total_cost_usd` log/sum file, no $50 stop). `scripts/smoke-real.sh` exists but: no ledger, hardcodes 3 haiku turns by hand, unsets CLERSE_CLAUDE_BIN, not wired to tests.
- `scripts/e2e-fake.sh` is stale: header and steps still drive Read mode (`keys r`, lines 6, 163, 190) which is deleted; it also steps through keys that the tour trimmed. Fix first or it fails.
- Hub tests/fixtures target the old Hub (menu-1..4, misc-5..7 screens); will be replaced with Recent/Archive/marks/Waiting/Settings tests. `clerse-ui/tests/derive_scene.rs` will need updates for each canvas change (large, brittle: keep batches small).
- Missing real captures (`fixtures/claude/` has none of these): subagent (Task/Agent tool with `parent_tool_use_id`; SendMessage only appears in 3 files as a tool name), subagent model+effort fields, TaskCreate/Update inside a subagent, `--permission-mode` auto/bypass (the exact flag values and what `auto` does), `--effort`/`--model fable` init echo, `/clear`-style fresh session, describe tool, `/compact` pass-through, `slash_commands` is present in init of several files (usable already), AskUserQuestion exists (ask.ndjson), ExitPlanMode exists (plan.ndjson), TaskCreate exists (plan_tasks, btw_tasks).
- Tape-driven UI: tapes cover allow/deny/ask/fork/long-stream only; need tapes for archive/collections, subagents, slash list, rules list, cost.
- No headless check that a chat drags/resizes (needs gpui mouse tests in canvas_input.rs style; existing helpers there).

## E. Risks
- GPUI: custom shapes with concave fillets and clip-reveal animations (radial arc, popouts) cost time; existing theme shapes (TH/shapes) help. Text input features (slash/@ suggestion list that bulges out of the composer, cursor in queue edit) are custom in chat/input.rs. Fullscreen page-level "Fullscreen" is not an app feature.
- Large-canvas performance: derived scene per frame (derive/mod.rs) + free chat placement; many windows at 80% zoom text rendering (TextInput per window) unmeasured (scripts/measure.sh exists).
- Dragging chats with their section (Views, branches, frame) + overlap push-down ("mover precedence", IX 4765) is the riskiest canvas batch: interacts with derived layout (placement.rs rule "w/h 0 keeps derived size") and undo entries (layout before/after).
- Unknown CLI behaviour: recorded on 2.1.339 by B4, findings with exact fields in `fixtures/claude/README.md` ("Findings on CLI 2.1.339"): `--permission-mode auto` is `auto` and skips the bridge for Write/Bash; plan mode answered on Sonnet with `--model haiku` (2 samples; plan with sonnet/opus/fable untested); subagent lines carry `parent_tool_use_id` plus `task_*` system lines; a literal `/clear` starts a new session in the same process and deletes no file; `--model fable` is `claude-fable-5-2` and the API accepts it (a one-word turn cost $0.51); Task tools are never asked in a chat or a btw. Still unknown: whether a describe tool can be offered without changing the `--tools` allowlist cache prefix (ADR 0010 says changing tool flags breaks prompt cache for btw).
- Real-tier budget: $50 total; each real capture (subagent, permission modes, slash) should be one haiku run, logged in the ledger (not built yet).
- Process: CLAUDE.md says protocol, driver, permission bridge, anything touching auth/safety is hands-on (small steps, owner review): items B.3-B.5, B.9 cannot be looped overnight without a stop point.
- Spec text is partly stale (Hub §9, radials §7): an overnight agent reading only V010-SPEC will build the old Hub. Point agents at slim plan + this map.

## F. Suggested batch order (from the owner's order: tests -> Hub -> canvas)
1. Test setup: fix e2e-fake.sh (drop read mode), add ledger + `CLERSE_REAL` helper + `#[ignore]` pattern, record missing fixtures (subagent, modes) in ONE real batch.
2. Hub: (a) delete Starred/Trash/Suggested/Organize/palette/chips; (b) Recent/Archive + collections store; (c) marks space/v/x/p/dd; (d) Waiting list; (e) Settings pages Daemon/Usage(Claude)/Permissions rules/Cost; (f) archive-restore-on-send.
3. Canvas, finest: rail; Add menu; + menu; model/effort check; chat drag; resize; reset; full screen; Tidy+tile; radials; btw history list; retry/edit switcher; subagent strip; slash; @file; description; modes.

## G. Follow-ups (deferred from review)
- `crates/clerse-daemon/src/features/clear.rs::delete_transcript_in`: check-then-unlink by path has a theoretical TOCTOU window if `<root>/<key>` is swapped between canonicalize/stat and `remove_file`; replace with `unlinkat` relative to an opened dir fd (`O_NOFOLLOW | O_DIRECTORY`) once a safe wrapper (`rustix`/`nix`) is adopted (not added in B1fix per no-new-crate rule).
