# Clerse v0.1.0 spec (written by the side chat 2026-11-30, owner-reviewed decisions)

The final rule for every v0.1.0 feature. Build from THIS file, not from the review log in `docs/archive/V0.md` (that log has
corrections layered on top of each other; where they disagree, this file wins). If something here is unclear, take the
reversible default, log it in `docs/status/HUMAN.md`, and continue.

v0.1.0 = first usable version: the whole v0 preview below, in the GPUI app, on real daemon data. Messy is fine;
the owner starts testing it. Roadmap after: v0.2.0 bug fixes, v0.3.0 branches, v0.5.0 subagents (messaging agents directly).

**Updated 2026-12-07 (canvas tour, owner picks).** The section "2026-12-07 tour decisions" below wins over older text
in this file. The preview's Tour screen (Decided list) has the full wording.

Preview: https://claude.ai/artifact/Dsov1rxCvjp3Abk2fJqQ1G (v19 already has batches 1 and 2; phase 1 adds the rest).
Status per item: [v19] = already in the preview; [P1] = add in phase 1 (preview); everything goes into the app.

## Not in v0.1.0 (do not build)
- Messaging a subagent directly ("Message this agent" box). The directory itself ships read only (tour decisions).
- Read mode (`r`, rail Canvas/Reader, Hub `r`). Code removed 2026-12-07 (preview and app; in git history); section 8 is post-v0.
- Antigravity task: another model's agent is just another chat window (also removed from the artifact 2026-12-07).
- Canvas keys beyond the trimmed set (tour decisions). The features stay, mouse only.
- Terminal of any kind (the terminal View / `t` in v19 gets removed in P1). Real terminal is post-v0.
- Branch line that tracks a scrolled-away message (Branching review, v0.3.0).
- Chat-to-chat messages, image-usage cutting, OpenCode Go models (POST-V0 ideas).
- Files view and Columns view in the Hub.
- Settings UI beyond what exists. "Deferred from v0" list in archive/V0.md (fallback tool row, long output, plan approval
  card, plan auto-update) waits for real use.

## 2026-12-07 tour decisions (win over older text)
- **Subagent directory: keep, read only.** A chat with subagents gets a slim strip on its top edge (eye, "N agents ·
  M running", one bar segment per step). Click opens one tab per agent: status, task, tool-call count, the agent's
  model and effort, its steps and last 3 tool calls. Esc closes. No message box: to tell an agent something, the user
  asks the main chat, which relays with SendMessage (delivered at the agent's next tool call; a finished agent cannot
  get it, docs/archive/plans/subagent-messaging.md). Backend to verify with a real capture: the stream carries each subagent's
  tool calls (parent_tool_use_id), its model and effort, and its TaskCreate/TaskUpdate steps. No steps -> show the
  tool-call count, no bar. In full screen the tabs drop down over the chat.
- **Chat description: only the user writes it.** Claude writes it only when asked: "Let Claude write it", a chat
  message or a btw that asks for it. Never automatic. Backend: Claude needs a way to set it on request (for example a
  describe tool over `chat.describe` with `by: agent`); no auto summary, no first-sentence rule.
- **Full screen (was Expand):** from any zoom the arrows set zoom to 80% and the chat fills the canvas between the
  top crumb and the bottom bar. Nothing else moves; Views and the minimap hide; text column widens to 1000 px. The
  arrows again restore the chat, the zoom and the camera. Replaces "fullscreen enters read mode".
- **Canvas keys (trimmed):** permission card y a n d, r reply; 1-9 answer a question; ctrl+c stop the turn; ctrl+m
  model and effort; text box Enter / Shift+Enter / `/` / Up-Down; u undo, ctrl+r redo, Esc close, `?` key sheet
  (also a `?` button on the rail). Every other canvas key is removed (`[` `]`, b, e, a, s, m, z, j/k, ...).
- **Minimap:** bottom-right map of every window as a tile; its − folds it to a "Map +" tab; on narrow screens it
  narrows to 170 px, then folds instead of vanishing.
- **Focus stage:** the bottom bar's Focus hides every other chat.
- **Add menu:** Chat, Note, Image, File (no Progress). A View added from the menu starts unlinked at the screen centre
  on the nearest clear spot; a View made from a chat starts linked.
- **+ menu in the text box:** Upload a file, Add an image, New note, btw (no "Link open Views").
- **Undo covers:** close chat / View / tab, delete btw / branch, move chat / View / branch, Tidy, hide / show
  children; 60 steps; layout only, never Claude's work. The Hub keeps its own undo.
- **Rail:** logo, Add, `?` keys, Waiting on you, Clerse, Settings. No Search, no Canvas/Reader.
- **Kept as is:** retry and edit attempts, Claude asks a question card, note and image Views, queued message,
  "also edited in" warning, dot trail, Section button.
- **Tile button gone:** Tidy tiles the Views beside the chat (240 px+ squares, columns the chat's height).
- **Hover radials:** arc fan out of the chat's edge, two round buttons per side, no labels, opens after 90 ms
  (replaces the half-ring look in section 7).
- **Left popups:** btw history (a list in the btw panel), Views list and Read popup grow out of the chat's left edge,
  300 px wide; one open at a time.
- **Branches are chats:** same window, ring and slash menu; open in the nearest free corner; nudging moves the fewest.
- Preview helpers (Guide, demo buttons, typed `demo ...` messages, sample tag) are dev side only; the app never ships them.

## 1. Workspaces and canvas
- Each workspace (= daemon project) has its OWN canvas: its chats, branches, Views, positions, camera. Opening a
  workspace from the Hub switches to its canvas; the crumb shows that workspace. [P1 in preview; app: canvas layout
  stored per project]
- Project picker: `$TERMINAL -e yazi --cwd-file=<tmp>`; the user quits yazi inside the wanted folder; Clerse reads the
  path and creates the project. Fallback when yazi is missing: system folder dialog (desktop portal, `rfd`) + recent
  projects in the Hub. No preview.

## 2. Chats (multiple chats)
- Create: Add > Chat or the Hub's New chat; titled "New chat" until its first message, then auto-named. [v19]
- Placement: a new chat goes BELOW the previous chat's whole tree (rows = chats, columns = branch depth). A growing
  tree pushes later chats down (Tidy). [v19]
- Switch: crumb title + caret opens a list (status dot, branch count); arrows/Enter/Esc; `[` `]` cycle; double-click
  title renames. Each chat tab carries its status dot. [v19]
- Per chat: own composer history (Up/Down), queue tray, Views. Two chats can run at once (built on v0.1).
- Close: no confirm. The chat leaves the canvas only; it stays in the Hub chat list with its status dot; reopening
  restores messages, branches and Views in its row; a running turn keeps running. App: "off canvas" flag per chat. [v19]

## 3. Undo
- One undo stack per surface; `u` undoes the last action in the focused surface, `ctrl+r` redoes. [v19]
- Canvas (per workspace): delete of btw / branch / note, chat close, window moves.
- Hub: archive (`dd`) and inbox decisions (y/a/n) [P1: inbox decisions]; collection move (`< <` / `> >`) and delete
  (`d d`) from the sidebar (H2b). (H1 cut trash, star and the old collection move; H8b re-points the Hub undo at the
  new Hub's actions.)
- Text fields keep their own ctrl+z.
- No confirm dialogs for undoable deletes (btw delete, branch delete). Daemon deletes become "mark deleted" + restore;
  purged later.

## 4. Views (one window type)
- Everything Claude or the user opens is a "View": a floating window with tabs. No Artifacts pane. [v19]
- Tab types. From Claude: diff (an edit), file (read/written), output (command output). From the user: note, image,
  file ("empty image/file" is only their waiting-for-content state). Progress: ONE shared tab merged with the Plan
  card = Claude's task-tool plan plus the user's own items. [P1: progress merge]
- Tabs drag out to a new View or onto another View; dragging a one-tab View by its tab just moves it. [v19 / P1 check]
- Clicking a file in a tool row opens a View (not the temporary popup). New Views appear top right of their chat. [v19]
- Collection panel: left side list of every artifact/View of this chat with its state (open, minimised, hidden,
  closed); click opens. `a` and the left radial toggle it. [v19]
- "Tile" = a layout action like Tidy: arranges the chat's open Views in a dwindle grid beside it (newest = big slot,
  narrow diff stacks, drag swaps, double-click maximises); moving one afterwards floats it. No tiling inside a View. [v19]
- Tidy arranges only the selected chat or branch and everything below it. [P1 check]
- Link: the chain icon is the only control. Click unlinks; on an unlinked View, click links to the CLOSEST chat, and
  hovering the chain previews the target with a dashed line. Linked Views are appended to the chat's context before a
  message when missing or changed since last sent; unlinked Views send nothing. No per-tab white "send to chat" dot. [P1]
- Look: View tab #3A3533, selected View #4A4542, light text; brick only on the selected CHAT. Tab strip #2B2A29, code
  body #161514, 1 px hairline between. Diff side by side, stacked when narrow. [P1 colours]

## 5. btw
- Panel: grows out of the chat's left edge; opened from `+` or the left radial; answered at once; nothing goes into the
  chat; auto-saved; closing hides it; footer "Pin to viewer" makes a note View. Approved as is. [v19]
- History: its own View (closed with x), opened from the left radial or the panel's clock. Rows: question, one-line
  answer, age; open one read-only with Back / Pin to viewer / Turn into branch / Delete. Delete: no confirm, `u` undo. [v19]
- Turn into branch: the branch RESUMES the btw's own forked session (store the btw's session id; no rerun, cache warm,
  it forks from when the btw was asked). The btw stays in history with a "→ branch" tag; the button jumps to an
  existing branch instead of making a second one.
- History is per chat.

## 6. Branching (ships as it is now; full review in v0.3.0)
- Keep the preview's current branching (b from any message, sage branch windows, from turn N header, auto-name,
  rename, hide, delete, shared-file warning, inherited meter), with these changes:
- Spawn: new branch below-right of its chat, overlapping it a bit; siblings stack under; deeper levels further right. [v19]
- Branch delete: no confirm, `u` undo. Branches get the same radials and everything a chat has. [v19]

## 7. Hover radials
- Left ring: btw history (toggles the history View) + collection panel (toggle). Right ring: New branch + hide/show
  all children (branches and Views; hidden = gone; coming back restores each one's open/minimised state). No Notes
  button. Same rings on branch windows. Mouse only; every action also has a key. [v19]
- Look: Caelestia popout style half-ring growing out of the edge with concave joins (like the btw/tool panels), bg
  #201F1E, the same light grey hairline border as every popout (branches too: no sage, no brick ring), grey icons,
  raised hover, small same-style labels, muted badges (brick only when something needs you), clip-reveal open.
  Opens after 200 ms hover. [v19]

## 8. Read mode (CUT from v0.1.0 on 2026-12-07; kept for post-v0)
Code deleted 2026-12-07. The full design (columns, branch reading, selection lines, pinned panel) stays in git:
`git show 959761d:docs/V010-SPEC.md`, section 8.

## 9. Hub (was "Menu")
- Name "Hub" everywhere. [v19]
- Remove the Files view and the Columns view, and their palette entries. [P1]
- Search bar: fix the Ctrl/K hints (they stack vertically and overflow). [P1]
- `dd` archives the cursor workspace (never a delete; Recent only, nothing in Archive); `u` undoes. Opening an
  archived workspace does not restore it (H1, menu.js; a send in it will, H5). There is no Trash.
- Workspace opening -> its own canvas (section 1). New workspace -> project picker (section 1). [P1]
- Waiting on you (H6, menu.js `makeWaiting`): a sheet over the Hub list, opened from the sidebar's Waiting row or the
  rail. One list of every pending request across all chats, soonest deadline first (no chips, no "Decided today"); the
  selected row opens in place: a countdown bar (from the request's `requested_at` to its deadline; no bar without it),
  the request as code (capped, `e` shows all), its buttons. Keys: j k move, y allow once, a always allow (`allow_always`),
  n deny, N deny with a reason, `c` copies the request, `↵` opens its thread, e more/less, u / ctrl-r take the last answer
  back / redo it (5 s hold), `?` the keys sheet, esc closes. Moved keys: `↵` no longer means anything else here; `c` is
  copy over Waiting (on the list it still opens, as `↵` does). Questions (AskUserQuestion) and plans (ExitPlanMode) are
  only denied or opened here (no y / a). Answers and timeouts are said on the sheet's line ("Allowed once: Bash make ·
  u undoes", "Timed out, denied: …"). The app keeps the stored decisions history; the sheet does not show it.
- Fix in P1 (from the Hub review, see archive/V0.md): Archive space crash (menu.js:650); Organize mouse marking and the second
  click closing the Hub; Organize bar keys s/a/d, v, ctrl+a, Tab, filter, New collection; Organize targets from real
  collections incl. Unsorted; New collection input with collapsed sidebar; crumb shows the right workspace; decided
  request rows; live counts ("n live" chip, sort label in footer); footer "/ search, f filter"; Archive footer hints;
  timers tick and resolve; chip empty text; details rows clickable and correct counts; palette finds workspaces and
  chats by name and follows the current chat; collapsed-sidebar hover label; no dropped keys during i/b animation;
  labels ("Archive 4", Organize location).
- **H1 port batch (2026-12-08): the app's Hub cut to what menu.js has.** Gone: the command palette (ctrl-k, `:`) and
  the rail Search entry that opened it, Organize (menu-4), the Suggested cards, Home's filter chips, the workspace
  details card with its chat list, the `m` collection field, and the `s` / `S` sort keys (the column headers sorted
  until H3). Starred and Trash went too (`*`, `z`, `v`): the sidebar views are Recent (no count) and Archive (count),
  and the daemon's migration 0017 turns trashed workspaces and chats into archived ones and drops the star. The Organize, details-row and palette fixes above no longer apply. The app had no list / grid / columns
  switcher. H2-H8 build the new Hub (docs/plans/port-run.md).
- **H2a port batch (2026-12-08): collections are a daemon store.** Ordered rows (`collection.list` / `add` /
  `move` / `delete` / `restore`, PROTOCOL.md), empty ones allowed; the Inbox is built in, first, never deleted or
  moved; a workspace is in exactly one (`collection_id`, archived ones keep theirs); deleting a collection moves its
  workspaces to the Inbox (soft: restore is the undo, in any order: it returns between its old neighbours, with
  those workspaces still in the Inbox). No rename. Migration 0018 turns the old free-text
  collections into rows. The sidebar's collection rows come in H2b.
- **H2b port batch (2026-12-08): the Hub sidebar as menu.js draws it.** `+ New`, Recent, Archive (count when > 0),
  "Collections" with one row per collection in list order and its count of non-archived workspaces (0 shown), "New
  collection" (a name field slides open and back; Enter adds through `collection.add`, empty or existing names send
  nothing, Esc or a press elsewhere cancels; on the icon sidebar it opens the sidebar first), pinned Waiting (badge;
  never the current row) and Canvas (back to the canvas; a toast when there is none), and the daemon card ("Daemon running" / "Daemon stopped", "n
  canvases, n chats"; a click opens Settings on its Daemon section). A collection row is a location: the list, the title, the
  status bar and the search placeholder ("Search {location}") follow it. `[` (on Home) and the top-bar chevron collapse to
  icons (240 <-> 68 px, 280 ms; a hover-label pill in icons mode); in a window under 960 px the sidebar shows icons
  until it is opened there. ctrl-h gives the sidebar the keys on Home (not over the inbox or a sheet): j k walk every
  row, Enter clicks it and hands the keys back to the list (ctrl-l too), the list's cursor goes quiet (grey pill),
  and on a collection `< <` / `> >` move it and `d d` deletes it (Inbox refusals are toasts). A delete's toast ("Deleted
  X, n canvases moved to Inbox · u undoes") and Home's switch to Recent wait for the daemon's answer, whose workspace
  list is also what the undo restores; a refused or failed collection change is the toast, and a refused delete puts
  the focus back. Status bar: location, `n of m`, `? keys`. Messages are toasts (2.2 s, centred over the Hub). Moves
  and deletes are on the Hub undo stack.
- **H3 port batch (2026-12-08): the Hub list as menu.js draws it.** Title (a folder icon on a collection), a head
  with the count ("All canvases" / "Archive canvases" / "Canvases"), column names, then rows: the Claude mark, Name,
  Collection (not inside a collection), Chats, Last active, Status. Always newest first; the column names do not
  sort. Recent with no filter open groups rows into Today / This week / Earlier by the local calendar (midnight;
  day 7 is Earlier). Last active reads "just now", "n min ago", "n h ago" (under 4 h), "today H:MM", "yesterday",
  "n days ago", then "Mon D" ("Mon D YYYY" in an earlier year). Status is a pill: "waiting n s" counts down to the
  canvas's nearest request deadline, else "running m:ss" counts up from its oldest streaming reply (kept current
  for every canvas by the daemon's `project_activity`, PROTOCOL.md); it ticks each
  second, and the app's 1 s tick redraws only while something counts, or on the Hub when the minute
  turns (the "n min ago" texts and the groups; the app reads the system zone again each time the Hub
  opens). Columns shrink (Name first) and then hide
  (Chats, Collection, Status, Last active) so cells never overlap. `/` opens the name filter in the top bar (a
  fresh one; a click on the box keeps the text); it matches canvas names only and turns the groups off; Down hands
  the keys back to the list; Esc ends a live range (its rows stay marked), then clears the marks and the cut, then
  closes the filter, then goes Home, then does nothing: Esc never leaves the Hub (Tab does). Empty lists say why:
  "No canvases yet" (with New canvas), "No canvases in X", "No canvases match", "Nothing archived", "No recent
  canvases". A click selects a row, a click on the selected row opens it.
- Marking (H4a, Yazi-style, menu.js 256-292): outside Archive `space` marks the cursor row and steps down, `v`
  marks a live range to the cursor (a second `v`, Esc or another location keeps its rows as marks), `x` cuts the
  marked canvases (else the cursor's) and `p` pastes them into the collection on screen, or the sidebar's focused
  collection ("Already in X", "Nothing cut", "Paste goes into a collection" otherwise). `d d` archives the marked
  canvases, else the cursor's, all but the running or waiting ones (the status pill's source): "Archived n
  canvases, k running kept"; when all are busy, "Chat is running, can't archive" and nothing changes. Marks and
  the cut are held by canvas, so they outlive a filter and a change of location; reopening the Hub clears them.
  Marked rows have the pill fill (under the cursor too), cut rows fade to .42, and the status line counts "Range",
  "n marked", "n cut". A move or an archive is one `project.update_many` (all or nothing) and one undo entry.
- Drag to move (H4b, menu.js 1186-1211): rows in Recent and a collection (not Archive) drag onto a sidebar
  collection row (Inbox too, also in the icon sidebar); Recent, Archive, Waiting and New collection take nothing.
  A drag takes the picked canvases (marks + live range) if it starts on one of them, else the pressed row's canvas.
  The row under the pointer lights in the accent. A drop is the same move as `p`: canvases already there stay out
  ("Already in X" if none moves), moved ones leave the cut, marks end, one `project.update_many`, one undo entry,
  "Moved n canvases to X". Released anywhere else does nothing. Rust: gpui's 2 px drag threshold (the preview's
  browser ~4 px) and a name pill as the ghost (the browser's default ghost has no equivalent).
- **H7b port batch (2026-12-08): Settings > Permissions as menu.js draws it.** One card: Approval timeout (a slider
  10-120 s in steps of 5, h / l; a stored value outside shows its number with the thumb at the end), "When the timeout
  passes" (Deny and keep going / Deny and stop; Enter opens it, `global/permission_on_timeout`) and the Model row we
  kept. Then "Always allowed n": the tools `allow_always` stored (ADR 0012: kept until removed, no "until the daemon
  restarts" caption), each with its canvas and time; `d d` or `x` removes one (it folds shut, toast "{tool} in
  {canvas} asks again. u undoes"), `u` puts it back on the Hub undo stack; "Nothing yet. [a] in Waiting adds one."
  when empty; the note "Covers the whole tool in that canvas." misc-7's per-tool timeouts and toggles are gone (no
  backend).
- **H7c port batch (2026-12-08): Settings > Usage (Claude only).** The daemon parses Claude's `rate_limit_event`
  (`unifiedWindows`, ignoring unknown fields), merges the latest per window with a `received_at` stamp into
  `settings` `global/usage.claude` and emits `usage_updated` to every connection. The page shows Claude Code's
  foldable header (`updated {ago}`, folded mono percentage summary) and the two CLI windows (`Current session`
  `five_hour` with `Resets in {h} h {m} min` and `This week` `seven_day` with `Resets {Wkd H:MM}`, 160x6 bars), or
  `No report yet. Usage appears after your first chat.` before any report arrives. No per-model Fable row and no
  Antigravity/Codex blocks.
- **H7d port batch (2026-12-08): Settings > Cost (Claude only).** The daemon persists each turn's `result.usage`
  token counts on `NodeContent.usage` going forward and aggregates the last `days` local calendar days (client
  `tz_offset_min`) via `usage.cost` over assistant nodes' per-turn `cost_usd` (never `session_cost_usd`), including
  archived canvases. Turns without recorded tokens contribute dollars but not tokens; when no tokens are recorded at
  all, the token card and Tokens column show `—`. The page shows the 30-day date range, headline total, Claude Code
  100% tile, 3-cell token card (`Input · uncached`, `Input · cached`, `Output`), custom-painted daily bar chart with
  nearest-column hover halo and floating tooltip (with average comparison), and "Where it went" top-5 + `Other` table
  by `Canvas` / `Section` / `Model` (cycled with `c` or pill clicks), or `No cost yet. It appears after your first
  chat.` when empty. No Codex or Antigravity series.

## 10. Plan card
- UI approved (ring n/total, green checks, strikethrough, spinner; Dismiss hides, inline Plan note reopens). Merged
  with the progress tab (section 4).
- Backend: `claude -p` has NO plan tool by default. Pass `--tools` with the built-in tools Clerse wants PLUS
  `TaskCreate,TaskUpdate,TaskList` (verified 2026-11-30: tools appear and Claude uses them; `CLAUDE_CODE_ENABLE_TASKS`
  does nothing; `TodoWrite` is gone). `--tools` is an allowlist: list every built-in tool on purpose, and log tools in
  the init event that are not in the list. Build the plan from TaskCreate (subject, description, activeForm) and
  TaskUpdate (taskId, status). Skip events with a parent_tool_use_id (subagent tasks). Each branch has its own plan.
- btw ticking: a btw's TaskUpdate is applied by the daemon as a tick overlay on the main chat's plan, and the main
  chat gets a short note on its next turn (revive the removed plan_ticks / PLAN_HINT logic with the new tool shape).
  Check that TaskUpdate passes under `--permission-prompts none`.

## 11. Before/After switch in the preview
- Add a "v0" option that hides post-v0 features instead of deleting them. [P1] (2026-12-07: post-v0 items are hidden
  with `data-postv0` unconditionally; the subagent directory is no longer one of them.)

## Backend work list (phase 2)
Done in run 7 (2026-11-30, now on main): task-tool plans with btw ticks, btw -> branch, soft delete + restore, off-canvas
chats, Views in the database, linked Views in the context, inbox list, canvas per project, project picker, streaming
kept in memory. Record: `docs/status/PROGRESS.md` "Run 7"; the original list: `git show 959761d:docs/V010-SPEC.md`.
