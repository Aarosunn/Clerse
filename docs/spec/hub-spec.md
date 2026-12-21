# Hub port spec (from docs/artifact/menu.js 1273 lines + docs/artifact/menu.css 511 lines)

Line numbers are menu.js unless marked css. Port Claude-only. Waiting (H6) and Settings (H7) are out of scope; only their sidebar rows are listed.
"S" is the preview's single state object (line 120).

## 0. Global facts

- The Hub is one screen (the list) plus overlays. Layout: top bar 64px, then body = sidebar + card + 16px right gutter. The card (`.cm-card`, radius 20, bg card, margin-bottom 17) holds padded content (padding 22 28 21) and a 36px status bar.
- Sidebar width is 240, or 68 (icons only). `layout()` (761): icons = (viewport < 960) OR (not S.showSb). `mainW = viewport - sbw - 16`. Under 960 px the sidebar is forced to icons, but `[`, the toggle or an add button still expand it ("wideAnyway").
- Sidebar open/closed persists: localStorage key `clerse.menu.sidebar`, default open (`lsGet` 116). Port as a persisted UI setting.
- `open()` (1176-1231) resets on every Hub open: cursor 0, search null, list = Recent, marks, cut and range cleared, name field closed, keys sheet closed, zone = list. NOT reset: `S.coll` (the viewed collection survives) and the undo stacks.
- The pointer vs keyboard: after a real mouse move (>=3px) `S.kbd=false`, which hides the sidebar keyboard focus mark. Any key press sets it back (1151, 1190-1196).
- No command palette: ctrl-k and `:` do nothing (comment at 1155). `ctrl` / `meta` / `alt` combos other than ctrl-r, ctrl-h, ctrl-l are ignored (1161).
- Toast (css 99): absolute, centred horizontally, bottom 62px, padding 7 14, bg #201F1E, border 2px #393736, radius 10, colour #ECEBE7, 600 13px, shadow 0 10px 24px rgba(0,0,0,.4), no pointer events. Auto-hides after 2200 ms (`hubToast` 797). One toast at a time (a new one replaces it).

## 1. Data model (H2a collections store)

Preview (86-117) has `NAV`, `COLLECTIONS`, `WORKSPACES`, `ARCHIVE`. Real model to build:

- `NAV` (87): two fixed entries, not stored: Recent (icon `clock`) and Archive (icon `archive`, shows a count).
- Collection: `{name, order}`. `COLLECTIONS` (91) is an ordered list of names. Inbox is always first, is the default for canvases with no collection ("where canvases with no collection land; always first"), and cannot be deleted. Preview sample names: Inbox, Clerse, Desktop, School, Career, Learning (sample data, do not seed).
- A canvas belongs to exactly one collection through a field `coll` (a collection name; in the port use a collection id). Archived canvases keep their `coll`. A canvas has: name, coll, thread count ("Chats"), agent, last-active, status (null or running/waiting).
- Archived state: a canvas is in the ARCHIVE list OR the WORKSPACES (Recent) list, never both. In the port: a boolean `archived` on the canvas. The preview moves between two arrays.
- Ordering: both lists are "kept newest first: no sorting" (182). Archive and restore and New all `unshift` (put at the top). Moving to another collection does not reorder. The port should order Recent by last-active desc and Archive by archived-at desc (archive puts the canvas on top of the Archive list).
- Counts (143-147, 159-161):
  - Recent row: no count. Archive row: count = number of archived canvases (all collections). Waiting row: badge (H6).
  - A collection row's count = number of NON-archived canvases whose coll is that collection. Archived canvases are not counted.
  - Zero is shown as "0" only for a collection the user added (preview flag `x[2]` or `S.newColls`), otherwise a zero count is hidden (null). Simplest port rule: show the count always including 0 (state this as a builder call if keeping the exact preview behaviour is not needed). Exact preview rule: show 0 for user-added collections, hide for seeded ones.
- Add collection (`addCollection` 949-954): trim the name; ignore silently if empty or if an identical name (case-sensitive exact) already exists; else append to the END of the list with count 0; the name field closes. NOT undoable (no hubPush). No toast. The preview has NO rename. (Do not build rename in H2a unless the owner asks.)
- Delete collection (`delColl` 866-875): triggered by `d d` with sidebar focus on a collection row. Inbox: toast `Inbox can't be deleted`, nothing else. Otherwise every canvas (Recent AND Archive) with that coll gets coll = Inbox; the collection is removed; if it was the viewed one, `S.coll = null` (shows All canvases, list stays Recent). Toast: `Deleted {name}` + (if moved>0) `, {n canvas|canvases} moved to Inbox` + ` · u undoes`. Undoable as `delete collection {name}`: undo restores the same canvases' coll to `name` and re-inserts the collection at its old index; redo repeats the delete.
- Reorder (`moveColl` 877-885): keys `<` `<` = up, `>` `>` = down (see 3b), only with sidebar focus on a collection row. Swaps with the neighbour. Inbox never moves, and nothing may move into index 0 (so the first non-Inbox collection cannot go up); moving past the end does nothing. Silent when refused (no toast). The sidebar cursor follows the row. Undoable as `move collection {name}` (undo and redo both swap again). There are no clickable << >> controls; reorder is keyboard only (it is also listed in the keys sheet).
- Collapse: there is no per-collection collapse/expand. "Collapse" only means the whole sidebar (icons-only). See section 2.
- Move canvas to a collection: `moveTo(objs, name)` (268-276): sets coll for each. Pushes undo `move {n canvas|canvases} to {name}` (undo restores each canvas's previous coll). Clears marks and the v range. Count of the destination pulses (css `cmBump`: at 40% scale 1.5 and colour accent, .5s cubic-bezier(.32,.72,0,1)). Toast `Moved {n canvas|canvases} to {name}`. Pluralisation helper `plural(n)` = `"{n} canvas"` for 1 else `"{n} canvases"` (266).

## 2. Sidebar (H2b)

Render: `sidebarRaw` (153-168), `navRow` (138), `topbar` (131), `toggleSb` (770-787), `extShow` (1004-1030).

### Rows, top to bottom (240px mode)
1. `+ New` button (`.cm-new`): title attr `New canvas from a folder`; label `New`; icon plus 16. Opens the folder dialog (section 6). Size 118x44, margin 0 0 14 4, padding-left 15.5, gap 11, radius 10, bg accent #8a4a3b, border 1px accent, font 500 14px Geist, colour cursor-text #f7eeea. Hover bg+border #9a5545; active scale .97, bg+border #7f4132. Keyboard focus ring: `0 0 0 2px #151413, 0 0 0 4px text`.
2. Scrolling list `.cm-navs` (flex 1, scrollbar hidden):
   - `Recent` (icon clock 15), no count.
   - `Archive` (icon archive 15), count = archived canvases.
   - Section header `Collections` (`.cm-sh`: height 29, padding 0 11 0 14, margin-top 12, 12px, colour hint #78766f).
   - one row per collection in order (icon folder-closed 15, label, count right-aligned). Row id `c:{name}`.
   - when adding: a name-field row slides in ABOVE the `New collection` row (see below).
   - `New collection` row (icon plus 15, label `New collection`), always last in the list.
3. Pinned below the list (outside the scroll): `Waiting` row (icon circle-alert; badge = pending count, H6; `.cm-inboxrow` margin 0 0 6) and `Canvas` row (the Clerse mark in #c2553f, 15px; title attr `Back to the canvas`; click goes back to the canvas; dimmed `.off` opacity .4 and non-clickable when there is no canvas: toast `No canvas yet: + New adds one`).
4. Daemon card (`.cm-daemon`, section below).

### Row look (css)
- `.cm-nav` height 38; inner div height 36, padding 0 11 0 14, radius 8, colour t2 #a9a7a2, font 14px. Icon colour hint. Label margin-left 13, flex 1. Count: 12px mono (Geist Mono), colour hint, 1.5px lower.
- Hover: bg pill #2a2928; active: bg ctrl #323130. Current row (`cur`): bg pill, text colour #ecebe7, icon text colour. The current row follows the location: `current = S.coll || TITLES[list]` ("Recent" / "Archive" / the collection name). The Waiting and Canvas rows are never current.
- Drop target highlight while dragging (`.cm-nav.drop>div`): bg accent, colour cursor-text, radius 8, .12s.
- Keyboard focus on a sidebar row (`kfoc`, only while the keyboard is in use): bg pill, text and icon colour #ecebe7; the list's own cursor row goes quiet (bg pill instead of accent, `.sbfoc .cm-tr.cur`) and the sidebar's `cur` row loses its fill unless it is the focused one.
- Sidebar padding: 5px 12px 0.
- New-collection field (`.cm-addc` css 9): width 100%, height 36, padding 0 11 0 14, gap 13, radius 8, bg pill, border 1px kborder #393736, colour hint; icon folder-closed 15; input (`.cm-cinput`) 14px Geist, colour text, caret accent-text #e0a08c; placeholder `Collection name`; aria-label `New collection name`. Slide-in `cmSlide` .28s cubic-bezier(.32,.72,0,1). Focus is placed in the input. Enter commits (`addCollection`), Esc or click-away cancels (the field slides back up, 280 ms, `cancelField` 921). Clicking `New collection` while the sidebar is icons-only first expands the sidebar, then opens the field after 280+40 ms (978).

### Daemon card (`.cm-daemon` 167, css 33-35, 148-153)
- Pinned at the bottom. Click opens Settings > Daemon (H7); keyboard focus style: bg pill, radius 8, colour text.
- Layout: padding 8 26 6, margin 0 -12 (full sidebar width), flex gap 10, `border-top 1px solid #222120` (div), font 12px, cursor pointer, hover bg pill, active bg ctrl.
- Content: server icon 13 (colour hint, margin-top 2) then two lines: `Daemon running` (colour hint) and below it (margin-top 6, colour faint #57554f) the counts line `{n canvas|canvases}, {m chats}` (preview filled data hard-codes `13 canvases, 81 chats`; blank data `0 canvases, 0 chats`). Port: live counts from the daemon, active canvases and total chats. Preview never pluralises "chats" (builder: `1 chat`).
- The status text is static `Daemon running` in the preview. The real app should show `Daemon stopped` or similar when the socket is down (not designed; H8b should pick the plain wording and note it).
- Icon mode: daemon card width 100%, centred, padding 14 0, only the icon shown, margin-bottom 20.

### Sidebar collapse / expand (`toggleSb`, `[`)
- Toggle button `.cm-tgl` in the top-bar brand: 30x30, radius 8, colour t2, hover bg pill + text colour; right 6 of the brand when expanded (title `Collapse sidebar  [`, chevron-left 17), `right:-38px` when collapsed (title `Expand sidebar  [`, chevron-right 17). Key `[` toggles (only when no overlay).
- Brand: 240 wide (collapsed 68, padding-left 24). Mark 24px + `clerse` (600 16.4px) when expanded; mark only when collapsed. Click the brand = back to the canvas (`No canvas yet: + New adds one` toast if none).
- Animation: width 240<->68, 280 ms, `cubic-bezier(.4,0,.2,1)`. Collapse: labels fade out in .13s; expand: labels fade in .13s after a .13s delay. Skipped (instant) under reduced motion or when forced narrow.
- Icons-only layout (css 14-25, 87-92, 240-241): sidebar width 68, items centred, each nav inner 44 wide, label and count hidden, New button 44 wide icon only (margin-left -4 wrapper), section header becomes a 1px divider (margin 12 8, bg div), the name field is hidden, Waiting row margin-bottom 18, daemon margin-bottom 20. Waiting badge becomes an absolute dot at top 2, left 21. Icon scale 1.18 and colour text on hover or focus (.22s).
- Hover-label pill (`.cm-ext`, `extShow` 1004): in icon mode, hovering or keyboard-focusing a row shows ONE floating label pill that glides between rows: position fixed, z 300, height 52, left = sidebar right edge, top = row centre - 26, width fits the content, bg app #131211, colour text, 14px, radius 0 12 12 0, concave 12px fillets above and below where it leaves the edge (radial-gradient `transparent 11.5px, app 12px`). Content (`.xin` height 52, padding 0 18 0 6, gap 12): the row label, then the count (12px mono hint) or the Waiting badge. Reveal by clip-path .24s `cubic-bezier(.2,.9,.25,1)`; glide top and width .22s same easing; label cross-fade 160 ms ease-out. Mouse-leave hides after 80 ms; a keyboard-focused row keeps its label up. Clicking the pill clicks its row. Instant under reduced motion.

### Top bar
- Search box (`.cm-search`): height 36, padding 0 10 0 12, gap 10, radius 10, bg pill, 1px transparent border (hover: kborder), max-width 560, centred in the free space (`.cm-sw` padding 0 8), search icon 15 colour hint, placeholder text 13.5px hint. Placeholder = `Search {viewed collection or Recent/Archive}` (`searchHint` 130), e.g. `Search Recent`, `Search Clerse`. When active it shows an input (14px Geist, caret #c9553f, placeholder `Filter`). Click the box = start filter (same as `/`).
- Right: settings sun icon 16 (opens Settings, H7), 43 wide, colour hint, hover text; `.cm-ctl` padding-right 24.

### Status bar (`status` 169, css 41-48)
Height 36, padding 0 20, border-top 1px rule #2c2b2a, 12px. Left: bold location (colour text, 500), `{cursor+1} of {rows}` (or `0 of 0`), then extra (hint): parts joined with ` · `: `Range` (while v is active), `{n} marked`, `{n} cut`. Right: a `?` keycap then `keys` (click opens the keys sheet).

## 3. The list (H3)

Code: `homeScreen` 212, `rows` 180, `tableHead` 187, `wsRow` 198, `tableFit` 231, `whenGroup` 250, `agentIcon` 50, `pill` 69.

- Title: location name, 600 24px/30px. In a collection view: folder-closed icon 22 (colour t2) + gap 12 + the collection name. Titles: `Recent`, `Archive`.
- Section head (margin-top 28): label then a count in 12px mono faint: `All canvases` (Recent, no collection), `Canvases` (inside a collection), `Archive canvases` (Archive); count = visible row count after the filter. Head style 13.2px hint, baseline gap 8.
- Table head (`.cm-th`): height 36, padding 0 14, gap 12, bottom border 1px rule, 12px hint. Columns (180 `COLS`): `Name`, `Collection`, `Chats`, `Last active`, `Status`. Name header width = fixed width + 28 (lead 16 + gap 12). A 16px lead column holds the agent mark.
- Row (`.cm-tr`): height 40, padding 0 14, gap 12, border-bottom 1px div #222120, 14px, colour t2, click: first click selects (moves cursor), click on the cursor row opens it. Hover (non-cursor): bg pill, radius 8. Cursor row (`cur`): bg accent #8a4a3b, radius 8, border transparent, all text cursor-text #f7eeea. Marked row: bg pill + a 5px dot at left 4 (accent; cursor-text on the cursor row). Cut row: opacity .42.
- Cells:
  - Lead: the agent mark (monochrome, 14px, colour a9a7a2; hover dad9d5; on the cursor row f7eeea). ONE mark per row, the canvas's main agent. Port Claude-only: draw only the Claude mark (`AGENT_SVG['Claude Code']`, 44). Skip `agentsPop` (55-58, the "also used here" chip on the cursor row, 3 css lines 101-102) and the Codex path (`AGENT_SVG['Codex CLI']`).
  - Name: 500 13.8px, colour text, ellipsised.
  - Collection: coll name (hidden inside a collection view).
  - Chats: thread count, 12px mono hint.
  - Last active: text, 12px mono hint. Preview strings: `4 min ago`, `1 h ago`, `today 9:12`, `yesterday`, `2 days ago`, `Nov 25`. Port: relative text from unix-ms: <1 min `just now`, minutes `N min ago`, hours `N h ago`, same day older `today H:MM`, `yesterday`, `N days ago`, older `Mon D`.
  - Status: empty for an idle canvas; otherwise a pill (below).
- Status pill (`pill` 69, css 35-39, 59-79): height 20, padding 0 7, radius 5, 11.5px mono 500, gap 6, 6px dot. Preview model: status is null (idle) | `running` | `waiting`. Waiting pill (`ask`): bg #b4473a (cursor row #c9553f), text #f1e3c8, dot pings (1.6s); shows `{label} {N} s` where N counts DOWN from the seconds left (permission timeout). Running pill (`live`): bg rgba(0,0,0,.2), dot breathes (1.4s); shows `{label} {m:ss}` counting UP elapsed. Label = FIRST WORD of the status text: preview samples `waiting on you`->`waiting`, `writing`->`writing`, `running tests`->`running`. Port rule: running -> `running`, waiting -> `waiting` (if a canvas has both, waiting wins; builder call). Ticks every 1000 ms (`tickPills` 74). Never ellipsised.
- Column fitting (`tableFit` 231-247), widths in px: design `[236, 124, 78, 115, flex]`, min `[140, 90, 50, 84, 128]`, gap 12, lead 44 (= 16 lead + 2x14 padding). Available width w = mainW - 56. Hidden columns drop in this order until the minimums fit: Chats(2), Collection(1), Status(4), Last active(3). Name is never hidden. In a collection view the Collection column is hidden from the start. Then any shortfall (design total - w) is taken from the fixed columns left to right, each down to its min. The Status column is the flex one (fills the rest, `fx`).
- Groups (`homeScreen` 218-220): only in Recent, with no collection selected, and `S.search == null` (an empty-but-open filter also turns groups off). Header row `.cm-gh`: height 38, padding-left 14, gap 8, bottom border div, 12px hint, label then the group's count (10.5px mono faint). Headers are not rows; j/k skip them. Boundaries (`whenGroup` 250, text based): `Today` = just now / min ago / h ago / today; `This week` = yesterday / N days ago; `Earlier` = everything else (dates). Port from timestamps: Today = local calendar day of now; This week = the previous days within 7 days (preview shows "2 days ago" as This week and "Nov 25" (12 days) as Earlier; exactly day 7 is undecided, pick < 7 days and note it); Earlier = older. Order is Today, This week, Earlier because the list is newest first.
- Filter (`/`, `searchHint`, `S.search`, 184): `/` (or clicking the box) opens an input in the top bar and focuses it. The match is a substring of the canvas NAME (the query is lower-cased; names are lower-case). It filters the current location (Recent, Archive or the collection). Enter = leave the input (blur) and keep the filter; ArrowDown = blur; Esc in the input = clear and close the filter. In the list, Esc clears the filter last (after range, marks and cut). Changing location (`go`, 843) or reopening the Hub clears it.
- Empty states (`empty` 125, `homeScreen` 217; centred, padding 56 24, message 14px t2, sub 12.5px hint):
  - viewing a collection with no (non-archived) canvases at all: `No canvases in {name}` / `Select canvases in Recent with space and move them here.`
  - no canvases yet in the whole app (preview "blank" mode, Recent): `No canvases yet` / `Open a folder to start your first chat.` plus a primary button `New canvas` (plus icon; same as the New button). Treat "no canvases at all" as this state.
  - Archive with nothing: `Nothing archived`; Recent with nothing: `No recent canvases` (sub text empty).
  - a filter with no match: `No canvases match`.
- Archive list differences: no groups, rows are not draggable, no marking (section 4).
- Row open (`openCur` 1096): Enter, or a click on the cursor row, opens that canvas on the canvas screen and closes the Hub. Opening from Archive does NOT restore (section 7).

## 4. Marking, cut, paste, archive (H4a) — `key()` 1041-1094, helpers 256-292

Key handling order in `key(k)`:
1. If the keys sheet is open: only Esc or `?` (closes it). If the folder dialog is open: j/k/arrows move, Enter opens, Esc cancels, everything else ignored.
2. `?` toggles the keys sheet. `[` toggles the sidebar.
3. `Esc` (1056): in this order, the first that applies: end an active `v` range keeping its rows as marks; else clear marks AND the cut list; else close the filter. Never leaves the Hub (v0).
4. If the sidebar has focus (`S.zone=='side'`), the sidebar keys (section 4b) are handled first.
5. `u` undo (everywhere, also in Waiting). ctrl-r redo (`onKey` 1156). `/` filter.
6. List keys below (zone = list). Anything else: ignored.

List keys:
- `j`/`ArrowDown`, `k`/`ArrowUp` (`step` 263): move the cursor within the visible rows, clamped (no wrap). `h`/`l`: nothing.
- `Enter`: open the cursor row.
- `space` (1084): toggle the mark on the cursor row (marks hold canvas objects, so they survive filtering and changing view), then move the cursor down one row (clamped). Disabled in Archive.
- `v` (1085): first press starts a range with the anchor at the cursor. While active, the picked set = marks + every visible row between the anchor and the cursor, inclusive (`picked` 256; live as the cursor moves; the status bar shows `Range`). Second `v` commits the range into marks and ends it. Esc commits the range to marks and ends it too. Disabled in Archive.
- `x` (1086): cut the targets: `targets()` = the picked set if any (marks + live range), else the cursor row. Stores them as the cut list, clears marks and range, toast `Cut {n canvas|canvases}: go to a collection and press p`. Cut rows render at opacity .42. Nothing moves yet. Disabled in Archive.
- `p` (1087): if a collection is being viewed, paste into it (`paste(S.coll)`); in Recent or Archive toast `Paste goes into a collection: ctrl h, pick one, p`. Disabled in Archive.
- `paste(name)` (277-282): if the cut list is empty toast `Nothing cut: x cuts the marked canvases`; remove from the cut set those already in `name`; if none left toast `Already in {name}`; else clear the cut list and `moveTo` the rest (undoable, toast `Moved ... to {name}`). The cut persists across changing location (that is how you cut in Recent, jump to a collection with ctrl h and paste).
- `d` `d` (1082; `twice` 265): first `d` arms, second consecutive `d` runs; any other key between resets (line 1042). In Archive or with no rows nothing happens (the second d is consumed). Otherwise `archiveMany(targets())`.
- `archiveMany` (283-292): canvases with a status (running or waiting) are refused. If ALL targets are refused: toast `Chat is running, can't archive` and nothing changes. Otherwise archive the rest: they move to the top of the Archive list (coll kept), marks and range cleared, they are removed from the cut list. Toast: `Archived {n canvas|canvases}` + (if some were refused) `, {k} running kept`. Undoable as `archive {n canvas|canvases}` (undo puts them back at their previous positions in Recent; redo re-archives). Archiving is never a delete. Note: targets include off-screen marked canvases (marks outlive filtering).
- The status bar counts: `{n} marked` = marks plus the live range; `{n} cut`.
- Archive view keys: only j k, Enter (open, no restore), `/` filter, `u`, ctrl-r, `[`, `?`, ctrl h/l, Esc. Space, v, x, p do nothing; d d does nothing. There is no key to restore: an archived canvas comes back only by sending a message in it (section 7) or by picking its folder in New (section 6).

### 4b. Sidebar-focus keys (1057-1075)
- `ctrl h` focuses the sidebar (the cursor starts on the row you are in), `ctrl l` returns to the list. Both ignored while typing in a field.
- Sidebar zone items (`sbItems` 802) top to bottom: New button, every nav row (Recent, Archive, collections, New collection, Waiting, Canvas), Daemon card.
- `j`/`k`: move between those items (clamped). `Enter`: click the item and hand focus back to the list. `d` `d` on a collection row: delete it (`delColl`); on any other row the `d` is ignored. `<` `<` / `>` `>` on a collection row: move up / down (`twice('chev', k)`). `p` on a collection row: paste into it; elsewhere toast `Paste goes into a collection`. `/`, space, v, x are ignored here.

## 5. Drag rows onto a collection (H4b) — listeners 1186-1211

- Rows are draggable (HTML5 `draggable`) in Recent and in a collection view; not in Archive. No custom threshold: the browser's native drag threshold (a few px of movement after mouse down). Port: start the drag after about 4 px of movement while the button is held.
- The dragged set (`dragstart` 1197): if the pressed row is part of `picked()` (marks plus live range), drag all of them; otherwise drag just that row. The clipboard text is the names joined by `, ` (not needed in the port).
- Drop targets: only collection rows in the sidebar (`.cm-sidebar .cm-nav[data-id^="c:"]`), including Inbox. Not Recent, Archive, Waiting, New collection. Works also in the icon-only sidebar.
- Hover highlight: `.cm-nav.drop>div` bg accent, colour cursor-text, radius 8; cleared on leave or end. One highlighted row at a time.
- Drop: drop set = the dragged canvases whose coll is not already that collection. If none: toast `Already in {name}`. Else remove them from the cut list and `moveTo` (undoable, count pulse, toast `Moved {n canvas|canvases} to {name}`). Dropping marks/range clears them (via `moveTo`). `dragend` clears the drag state.

## 6. New canvas, folder first (H8a) — 856-919, click 974

- The sidebar `New` button (and the `New canvas` empty-state button) opens a folder picker. In the real app: the SYSTEM folder dialog (portal or native), then `project.add` with the chosen path. Clerse never lists folders itself. The preview's dialog (`fdlgHtml` 895, `FTREE`/`FROWS` 888-894, css 208-227) is a MOCK of that window and must not be ported (no custom dialog).
- Preview dialog behaviour, for reference: opens with the first row selected; j/k move, Enter or double-click opens, Esc or Cancel closes. Title `Open Folder`, buttons `Cancel` and `Open`. Mock places: Home, Desktop, Documents, Downloads, Dev.
- After a folder is chosen (`fdlgOpen` 909), name = the folder's last path segment:
  - No canvas for this folder: `newCanvas(name)` (857): add a canvas with agent Claude, 0 chats, last active `just now`, collection = the viewed collection else Inbox, placed at the TOP of Recent. If the Archive list was showing, switch to Recent; clear the filter; cursor to row 0 (it is the new top row; in a group-less collection view it is first). No toast. Not undoable. It does not open the canvas by itself.
  - One canvas per folder (917): if a canvas for that folder already exists, do not create another (real: `project.add` returns the existing one; match by path, the preview matches by name). The Hub then switches to Recent, clears the collection view and filter, puts the cursor on that canvas, shows the toast `Already a canvas in {coll}, opening it`, and 1100 ms later opens it (`openCur`) and closes the Hub.
  - If the existing canvas is archived: it is first restored (removed from Archive, last active = just now, placed at the top of Recent, keeps its collection), and the toast reads `Already a canvas in {coll}, restored from Archive, opening it`. Not undoable.
- `newCanvas` also dedupes names (`name-2`, `name-3`, fallback name `new-canvas`); not needed with path identity.

## 7. Archived canvas restores on send (H5) — `noteSend` 1267, `openCur` 1101, caller index.html:4365

Exact rule in the preview:
- `openCur` sets `openedArch = name` only when the row was opened from the Archive list (and no overlay); every other open sets it to null. Opening does not restore anything.
- The canvas calls `ClerseMenu.noteSend()` at the very start of its `send()` for a non-empty message (index.html 4365; it runs BEFORE the "one turn at a time" check, so it fires even if the message is queued or refused).
- `noteSend`: if `openedArch` is set, clear it (one shot), find that canvas in Archive by name; if found, remove it from Archive, set last active `just now`, put it at the top of Recent. It keeps its collection. Not undoable, no toast.
- Preview quirk (do not copy): the flag is not cleared when you leave without sending, so a later send in a different canvas would restore the last opened archived one. Port the intended rule: a message sent in a canvas that is archived un-archives that canvas (key on the canvas id, not on a global flag).

## 8. Undo (H8b) — 788-801

- One Hub-wide stack `HU = {st, rd}` (undo, redo), max 60 entries (oldest dropped), a new push clears redo. Entry = `{title, undo(), redo()}`.
- `u` undoes, `ctrl r` redoes. Toasts: `Undid: {title}`, `Redid: {title}`, `Nothing to undo`, `Nothing to redo`. `u` is ignored in the filter input and while the keys sheet or the folder dialog is open.
- Undoable (titles verbatim): `move {n canvas|canvases} to {name}` (x+p, sidebar p, drag), `archive {n canvas|canvases}`, `delete collection {name}`, `move collection {name}`. (Also in H6: `{r0} in {r1}` for a dismissed Waiting row, line 690; out of scope.)
- NOT undoable: add collection, new canvas, restore from Archive (send or folder pick), cut, marks, filter.
- The Canvas has its own separate undo stack.

## 9. Keys sheet (HUB_KEYS 522-524, `keysSheet` 530) — verbatim

Title `Keys` with small text `? or esc closes`. Groups:
- `Keys here`: `j k` Move; `↵` Open; `/` Filter; `space` Mark or unmark; `v` Mark a range; `x` Cut the marked canvases; `p` Paste into this collection; `d d` Archive; `[` Sidebar; `ctrl h` Focus the sidebar; `ctrl l` Focus the list.
- `On a collection`: `p` Paste the cut canvases here; `d d` Delete (canvases go to Inbox); `< <` Move up; `> >` Move down; `drag` Drop canvases here.
- `Everywhere`: `u` Undo; `ctrl r` Redo; `?` Show or hide these keys; `esc` Clear marks, close the filter.
Style (css 111-119, 205-206): bottom sheet, width min(700, 100%-48), padding 24, bg card, border 1px #33312f, radius 14, shadow `0 16px 40px -8px rgba(0,0,0,.55)`, backdrop rgba(12,12,11,.35), rises 16px over .32s. Groups lay out in columns of 4 rows, gap 10 28. Key column 62 wide. Keycaps (`.cm-kbd`): 24px high, min 24 wide, padding 0 7, radius 6, bg #2e2c2a, 12px mono, colour text; in the status bar 20px high.

## 10. Colours and fonts (css 1-12 tokens)
app #131211, card #1b1a19, win #201f1e, raised #272625, pill #2a2928, ctrl #323130, cborder #33312f, kborder #393736, tag #393735, text #ecebe7, t2 #a9a7a2, hint #78766f, faint #57554f, accent #8a4a3b, accent-out #b0614c, accent-text #e0a08c, warm #9c5040, cursor-text #f7eeea, ok #8db592, div #222120, rule #2c2b2a, hl rgba(255,255,255,.045). Fonts: Geist 400 14px/1.3 body, Geist Mono for counts and pills. Waiting badge (css 45): height 16, min-width 16, padding 0 4.5, radius 8, bg #9c5040, colour #ecebe7, 600 10px/16px.

## 11. Preview-only: do NOT port
- Sample data: `COLLECTIONS` values (91), `WORKSPACES`, `ARCHIVE`, `W()` (93-110), `FILLED_*`/`BLANK_*`, `DATA`, `blank()`, `setData` (1262), `noCanvas()` demo semantics, `counts()` hard-coded numbers (267), `EMPTY` demo texts only as above.
- Codex and Antigravity: `AGENT_SVG['Codex CLI']`, `PICON` (48), `pic()`, `UICONS`, `USAGE` (settings usage page), `agentsPop` / `.cm-agx` and the per-row `others` list (109) = the "other agents used here" chip. Claude only.
- Demo timers: `T0`, `pillText` (the demo derives the clock from page load; port uses daemon timestamps), `tickPills` as written.
- Mock system folder dialog: `FTREE`, `FROWS`, `fdlgHtml`, css 208-227, `closeDlg` ghost fade.
- Web plumbing: `ClerseMenu` API (`open`, `close`, `onOpenThread`, `noteSend`, `resetInbox`, `canvasKeys`, `pending`), localStorage helpers, the `clersemenu:*` window events, `S.only` (menu opened from the canvas rail), ghost/slide animation helpers (`startGhost`, `placeGhost`), `extEl` DOM pill internals (port the visual spec in section 2), `data-bump` hack, `WT_SCRIPT_*` strings and everything from the Waiting/inbox section (294-519, H6) and Settings (`setKey`, `SET_NAV`, `settingsSheet`, usage/cost/permissions mounts, H7).
- `S.kbd` DOM class juggling: port as a "keyboard in use" flag that controls the sidebar focus mark.
