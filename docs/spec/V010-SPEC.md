# Clerse v0.1.0 spec (written by the side chat 2026-11-30, owner-reviewed decisions)

The final rule for every v0.1.0 feature. Build from THIS file, not from the old v0 review log (deleted 2026-12-20; that log had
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
- Settings UI beyond what exists. "Deferred from v0" list (fallback tool row, long output, plan approval
  card, plan auto-update) waits for real use.

## 2026-12-07 tour decisions (win over older text)
> **Note (2026-12-19, overnight run 3):** Parts of this section were superseded by the UX port: the Section and Tidy buttons were removed, the rail Add drawer has Chat and View only, branches tile inside their chat's section, Views are one item per card inside a chat's Views window (or loose), and the right radial was removed. See `docs/plans/parity.md` as the current truth.

- **Subagent directory: keep, read only.** A chat with subagents gets a slim strip on its top edge (eye, "N agents ·
  M running", one bar segment per step). Click opens one tab per agent: status, task, tool-call count, the agent's
  model and effort, its steps and last 3 tool calls. Esc closes. No message box: to tell an agent something, the user
  asks the main chat, which relays with SendMessage (delivered at the agent's next tool call; a finished agent cannot
  get it: the driver always passes `--fork-session`, and `--resume <agent id> --fork-session` fails with "No transcript
  found for agent ID", recorded on claude 2.1.332). Backend to verify with a real capture: the stream carries each subagent's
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
- Hub: its own stack, 60 entries; what it covers and its toasts are in section 9 (H8b). Waiting's answers keep
  their own 5 s hold.
- Text fields keep their own ctrl+z.
- No confirm dialogs for undoable deletes (btw delete, branch delete). Daemon deletes become "mark deleted" + restore;
  purged later.

## 4. Views (one window type)
> **Note (2026-12-19, overnight run 3):** Tabbed floating Views, Tidy, and active chain toggling were replaced by one-item View cards tiled inside each chat's Views window (or pulled out as loose cards) and an inert chain button. See `docs/plans/parity.md` (V1–V32, P2–P6) as the current truth.

- Everything Claude or the user opens is a "View": a floating window with tabs. No Artifacts pane. [v19]
- Tab types. From Claude: diff (an edit), file (read/written), output (command output). From the user: note, image,
  file ("empty image/file" is only their waiting-for-content state). Progress: ONE shared tab merged with the Plan
  card = Claude's task-tool plan plus the user's own items. [P1: progress merge]
- Tabs drag out to a new View or onto another View; dragging a one-tab View by its tab just moves it. [v19 / P1 check]
- Clicking a file in a tool row opens a View (not the temporary popup). New Views appear top right of their chat. [v19]
- Collection panel: left side list of every artifact/View of this chat with its state (open, minimised, hidden,
  closed); click opens. `a` and the left radial toggle it. [v19]
- ~~"Tile" = a layout action like Tidy (dwindle grid, `g`).~~ Gone (C14): Tidy tiles the Views beside the chat (tour
  decision "Tile button gone"); moving one afterwards floats it. No tiling inside a View. [v19]
- ~~Tidy arranges only the selected chat or branch and everything below it.~~ Superseded (C14, the artifact's
  `C.tidy`): Tidy works on the selected chat: its open Views tile beside it, its branches go back to their corner
  placement, other chats yield; one undo step. [P1 check]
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
> **Note (2026-12-19, overnight run 3):** Free corner-placed branch windows were replaced by tiled branch windows inside their chat's split-tree section (with docking onto the message version switcher on fold) and left-only radials. See `docs/plans/parity.md` (C21–C35, M19–M22, M50–M55) as the current truth.

- Keep the preview's current branching (b from any message, sage branch windows, from turn N header, auto-name,
  rename, hide, delete, shared-file warning, inherited meter), with these changes:
- Spawn: new branch below-right of its chat, overlapping it a bit; siblings stack under; deeper levels further right. [v19]
- Branch delete: no confirm, `u` undo. Branches get the same radials and everything a chat has. [v19]

## 7. Hover radials
> **Note (2026-12-19, overnight run 3):** The right hover radial and branch handle were removed (branching is now on the message action row / version switcher); only the left arc fan (Views list + btw history) remains. See `docs/plans/parity.md` (M45, M46) as the current truth.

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
Rewritten in H8b (2026-12-08) to what shipped on `main` in the port run (H1-H8b; artifact `menu.js` is the design
source). Name "Hub" everywhere. Code comments that say `hub-spec N` cite the numbered rules in
`docs/spec/hub-spec.md`.

**Screen.** Top bar: brand (back to the canvas), the sidebar chevron (`[`), the search box ("Search {location}",
same as `/`), the settings sun. Sidebar, top to bottom: `+ New`; Recent (no count); Archive (count when > 0);
"Collections", one row per collection in its order with its count of non-archived canvases; "New collection" (a
name field slides open: Enter adds, empty or taken names send nothing, Esc or a press elsewhere cancels); pinned
Waiting (badge = pending requests) and Canvas (dimmed with a toast when there is no canvas); the daemon card. The
daemon card reads "Daemon running" or, with the socket down, "Daemon stopped", and under it "{n canvas|canvases},
{m chat|chats}" from live data (canvases not archived, chats in every canvas; offline: the last counts the UI had).
A click or Enter on it opens Settings > Daemon. The sidebar collapses to 68 px icons (`[`, chevron, 280 ms; one
hover label); under 960 px it shows icons until opened there. Status bar: location, `n of m`, then
"Range", "n marked", "n cut"; `? keys` at the right. Messages are toasts (2.2 s, centred, one at a time).

**The list.** Recent (every canvas not archived), Archive, or one collection. Title, a head with the count, then
rows: Claude mark, Name, Collection (not inside a collection), Chats, Last active, Status. Newest first; column
names do not sort. Recent with no filter groups Today / This week / Earlier (local calendar). Last active: "just
now", "n min ago", "n h ago" (< 4 h), "today H:MM", "yesterday", "n days ago", "Mon D" ("Mon D YYYY"). Status pill:
"waiting n s" (nearest request deadline) else "running m:ss" (from `project_activity`). Columns shrink, then hide
(Chats, Collection, Status, Last active). Empty states: "No canvases yet" (with New canvas), "No canvases in X",
"No canvases match", "Nothing archived", "No recent canvases". A click selects, a click on the selected row opens.
Opening an archived canvas does not restore it; sending in it does (H5, daemon): it returns to the top of Recent
in its old collection. There is no Trash and no star.

**Keys** (the list's `?` sheet, verbatim menu.js `HUB_KEYS`, modal: only `?` and Esc close it, a press on its dim
too). Keys here: `j k` Move · `↵` Open · `/` Filter · `space` Mark or unmark · `v` Mark a range · `x` Cut the
marked canvases · `p` Paste into this collection · `d d` Archive · `[` Sidebar · `ctrl h` Focus the sidebar ·
`ctrl l` Focus the list. On a collection (sidebar focused): `p` Paste the cut canvases here · `d d` Delete
(canvases go to Inbox) · `< <` Move up · `> >` Move down · `drag` Drop canvases here. Everywhere: `u` Undo · `ctrl
r` Redo · `?` Show or hide these keys · `esc` Clear marks, close the filter. Also: Tab leaves the Hub (Esc never
does), ctrl-n the add-by-path field. Marking (Yazi-style) works in Recent and collections, not Archive; marks and
the cut are held by canvas (outlive a filter or a location change; reopening the Hub clears them). `d d` archives
the marked canvases else the cursor's, all but running or waiting ones ("Archived n canvases, k running kept";
all busy: "Chat is running, can't archive"). Rows drag onto a sidebar collection (the same move as `p`). The
filter matches names only. ctrl-h / ctrl-l move the keys between sidebar and list; Enter on a sidebar item clicks
it and hands the keys back.

**Undo (H8b).** One Hub stack, separate from each canvas's. `u` undoes, `ctrl r` redoes; at most 60 entries (the
oldest dropped); a new action clears redo. Toasts: `Undid: {title}`, `Redid: {title}`, `Nothing to undo`, `Nothing
to redo`. `u` is text in every text field (the filter, the collection name, Waiting's deny reason, Settings' Model), and
does nothing under a keys sheet. Undoable,
titles verbatim: `move {n canvas|canvases} to {name}` (x + p, sidebar p, drag), `archive {n canvas|canvases}`,
`delete collection {name}`, `move collection {name}`, and in Settings > Permissions `{tool} in {canvas}` (an
always-allowed tool removed). Each step is a daemon call (`project.update_many`, `collection.restore` / `delete` /
`move`, `allow_rule.restore` / `delete`). A step the daemon refuses is the error toast and leaves the stack (no half
state); one answered `not_found` (its target already gone) leaves it quietly. An undone move sends canvases whose
old collection is gone to the Inbox. Not undoable: add collection, New canvas, restore from Archive, cut, marks,
filter. Waiting keeps its own 5 s answer hold (below), not on this stack.

**Waiting** (H6, menu.js `makeWaiting`): a sheet over the list from the sidebar row or the rail. One list of every
pending request, soonest deadline first; the selected row opens in place: a countdown bar (from `requested_at`),
the request as code (capped, `e` shows all), its buttons. Keys: `j k`, `y` allow once, `a` always allow (the button and the
toast name the exact tool, as the rule does: `always allow Edit here`), `n` deny,
`N` deny with a reason, `c` copy, `↵` open its thread, `e` more/less, `u` / `ctrl r` take the last answer back /
again within its 5 s hold (with none held they say `Nothing to undo` / `Nothing to redo`: over Waiting they never
reach the Hub stack, whose steps include putting back a removed always-allow rule), `?` its keys sheet ("Keys: Waiting"), Esc closes. Questions and plans are only denied or
opened here. Answers and timeouts are said on the sheet's own line. No "Decided today" list.

**Settings** (H7a-H7d): a sheet with four sections, Daemon, Permissions, Usage, Cost (Claude only); `j k` pick a
section, `l` / Enter / ctrl-l into a page that has rows, Esc or ctrl-h back, Esc closes; `?` "Keys: Settings";
footer `? keys` only (each change is a `settings.set`, no save step). The sun reopens the last section (first time
Daemon); the daemon card opens Daemon. Daemon: Status Running / Stopped, Canvases
and chats, the real socket and data paths. Permissions: Approval timeout slider (10-120 s, steps of 5, h / l),
"When the timeout passes" (Deny and keep going / Deny and stop), the Model row, "Always allowed n" (ADR 0012: kept
until removed; `d d` / `x` removes, `u` puts back). Usage: Claude Code's session and weekly windows from
`rate_limit_event` (`usage.claude`), or "No report yet". Cost: 30 days from `usage.cost`, total, token card, daily
bars with hover, "Where it went" by Canvas / Section / Model (`c`), or "No cost yet".

**New canvas** (H8a): `+ New`, the empty list's New canvas and ctrl-o open the system folder picker (only with no
sheet or field open). One canvas per folder: `project.add` files a new one in the viewed collection (Recent,
Archive or a sheet: the Inbox); it becomes the cursor row, no toast, not opened. A folder that already has a
canvas: Recent, the cursor on it, "Already a canvas in X[, restored from Archive], opening it", and 1.1 s later it
opens; closing the Hub, a later add, or opening Waiting or Settings meanwhile cancels that open.

**Cut or deferred.** Cut: command palette (ctrl-k, `:`), the rail Search, Organize, Suggested cards, filter chips,
the details card, `m` collection field, sort keys, Starred, Trash, list / grid / columns views, "Decided today",
misc-7's per-tool timeouts and toggles, Codex / Antigravity usage and cost, Usage's per-model row. Deferred: a
click on the status bar's `? keys` (the key opens the sheet), the canvas `/usage` opening Usage (C20), collection rename, the "n live" chip (no backend
count), a provider per canvas (every row is Claude Code).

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
