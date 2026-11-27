# Clerse UI inspiration: handoff

Nov 27, 2026 · Aaron Sun

## Overview

Clerse is a keyboard-driven, canvas-native interface that drives the Claude Code CLI. It exists to make long, branching agent work easier to read than a linear terminal transcript. This set has two families of screens:

- **The workspace**: an infinite canvas (and a Reader view) inside a thick clay frame, where chat threads are folder-tab windows joined by lines.
- **The menu**: a plain full-screen file manager, modelled on Google Drive and Yazi, for finding and organizing workspaces, threads and files. It has no frame and no canvas.

One workspace is one project folder and one canvas. A collection is a plain folder of workspaces, not a canvas. All numbers and names in the mockups are sample data.

## Design tokens

Dark mode only. Neutral warm greys carry everything; one muted reddish orange marks the single selected thing.

| Token | Hex | Job |
| --- | --- | --- |
| Frame (clay) | #2F221E | Thick outer frame around the canvas, and the popouts that grow from it |
| Canvas | #141313 | Canvas surface, with faint dots (#222120, 24 px grid) |
| Window | #201F1E | Window body; raised parts #292827 |
| Section fill | rgba(168,128,116,.042) | Very subtle greyish-red fill behind grouped windows |
| Menu app | #131211 | Menu top bar and sidebar |
| Menu card | #1B1A19 | Menu main pane and side pane |
| Text | #ECEBE7, #A9A7A2, #78766F, #57554F | Primary, secondary, hint, faint |
| Accent | #8A4A3B | Selected window's tab; the cursor row in the menu |
| Accent outline | rgba(176,98,74,.34), #B0614C | Faint outline on unselected tabs; stronger on the selected tab, marked rows and keyboard focus |
| Accent text | #E0A08C | Waiting state (countdowns, "waiting on you") |
| Success / danger | #8DB592 / #DA8A7E | Diff additions, done; deletions, denied (always with a word beside it) |
| Attachment line | #8C8985 | Heavy grey connection |
| Branch line | #86503F | Thin muted orange connection |

**Type:** Geist for the interface, Geist Mono for paths, times, commands and code.

**Accent rule:** solid orange appears once per screen, on the one selected thing: the selected window's tab on the canvas, the cursor row or card in the menu. Everything else that needs emphasis uses a lighter grey, an outline or a small orange dot plus a word.

## Canvas workbench

The canvas sits inside a thick clay frame (#2F221E, about 18 px, 30 px corner radius). Frame pieces that hold controls grow out of the frame edge in the same colour, joined to it by concave fillets, so they read as part of the frame rather than floating panels.

- **Left rail (72 px):** grey "clerse" label (no dot), Canvas / Reader switch, new and search, inbox badge, daemon and settings at the bottom.
- **Top crumb:** a wide popout from the top edge that repeats where you are: workspace / thread / branch. Bigger type than the rest of the chrome.
- **Bottom bar:** a wide popout from the bottom edge holding canvas tools only: Section, Tidy, zoom.
- **Minimap:** bottom-right, minimizable with `m`.
- **Sections:** a very subtle greyish-red fill with a small label above. No borders, no dashed lines. They group windows, for example Context, Main thread and Branches.

Keep large frame-coloured panels out of the canvas: side content lives in scrollable columns on the canvas, not in clay drawers.

## Windows

Every chat thread is its own window, shaped like a folder: a tab on the top-left whose right edge is a curved slant, over a dark neutral-grey body (corner radius 0 14 14 14). Bodies scroll normally and fade at the top and bottom edges.

**Only the selected window looks different.** Its tab is solid orange (#8A4A3B) with a stronger outline. Every other tab is grey with a faint orange outline.

**Only the selected window gets the full composer:** mode tag, Continue / Branch toggle, context meter and model picker. Every other window shows a compact reply box. Selecting a window swaps which one carries the full composer.

Attachments (diffs, terminal output, files) start collapsed as small icons in the message margin and open as their own windows beside the thread, so the main chat stays readable. Stacked windows of the same kind (several diffs, several terminals) show offset folder tabs, like a stack of folders.

## Connection lines

There are two line types, and they answer different questions: what a message produced, and where a conversation split.

| Line | Means | Look | Leaves from |
| --- | --- | --- | --- |
| Attachment | This message produced or uses that thing (a diff, terminal output, PDF, file tree) | Heavy grey, 2.5 px, #8C8985 | The attachment icon in the message margin |
| Branch | A new thread split off from this message | Thin muted orange, 1.75 px, #86503F | The top of the message it split from |

Weight and colour carry the difference, so the two read apart at a glance. Both are boxy: right angles with rounded corners, no free curves, no circles at the ends. Each branch gets its own lane, so branch lines never overlap each other or cross attachment lines. The Reader view drops the lines entirely, since everything sits in one column.

## Parked and Context

- **Parked** items are branch windows folded down to just their tab. They are still separate chat threads, set aside to keep the canvas clear; opening one restores it in place.
- **Context** items are reference panels, not chats: a PDF, the file tree, notes. They feed the thread but you don't talk to them.

## Reader view

The Reader view shows the main thread as one readable column, with no connection lines. Attachments sit in scrollable columns on either side of the chat, on the canvas surface, not in frame-coloured drawers.

- Each side item lines up level with the message it belongs to, and stacks below the previous item when that would overlap.
- Side columns scroll on their own and show a thin scrollbar thumb, so more artifacts fit than the screen height.
- Messages carry small margin icons for their attachments; the open one is marked.
- Stacked items of one kind (several diffs) use offset folder tabs.

## Menu (file manager)

The menu is where you find and organize everything, and it deliberately drops the frame, the canvas and the folder windows. It borrows Drive's layout and Yazi's keyboard model.

- **Layout:** top bar (wordmark, search with `ctrl k`, live-session chip, list / grid / columns switch, settings), a sidebar, then a main card and an optional side card.
- **Sidebar:** New; Home, Recent, Starred, Running, Waiting on you, Archive, Trash; then Collections with counts; daemon status at the bottom.
- **Hierarchy:** collection → workspace → Threads, Files, Notes, Archive (plus real files such as `CLAUDE.md`). Branch threads are listed indented under their parent rather than drawn as lines.
- **Collections:** plain folders of workspaces. New workspaces land in Unsorted.
- **Cursor:** the one selected row or card is solid #8A4A3B with near-white text. The current sidebar item is a grey pill, not orange.
- **Marks:** rows marked with `space` get a 2 px #B0614C left bar, a faint warm tint and a filled checkbox. A selection bar replaces the header: Move to, Star, Archive, Move to trash.
- **Status line:** every screen ends in a Yazi-style status line: location, position ("1 of 13"), sort, then key hints.
- **Keys:** `h` `l` out and in, `j` `k` move, `space` mark, `v` range, `y` yank, `p` paste, `m` move, `/` filter, `i` details, `↵` open.

## Screen list

All screens are 1600 × 1000, exported at 2× (3200 × 2000).

| File | What it shows |
| --- | --- |
| canvas/canvas-1-workbench | The reference layout: Context, Parked, Main thread, Branches and Changes sections, both line types |
| canvas/canvas-2-folder-canvas | Main thread with stacked experiment folders and an Ideas section of folded windows |
| canvas/canvas-3-sections-board | All threads arranged by state: Waiting on you, Running, Exploring, Done |
| canvas/canvas-4-lanes | Main thread and branches as horizontal lanes, gutter lines on the left, attachments to the right |
| canvas/canvas-5-focus-stage | One thread centred at full size, everything else dimmed |
| reading/reading-1-scrolling-sides | One column of chat, attachments in scrolling side columns |
| reading/reading-2-side-opened | Same, with a side item opened |
| menu/menu-1-home | Pick-up cards, all-workspaces table, details pane |
| menu/menu-2-columns | Yazi columns: workspace, folders, thread tree, thread preview |
| menu/menu-3-files | Every attachment in a workspace as preview cards, grouped by thread, with a diff preview |
| menu/menu-4-organize | Three marked workspaces, selection bar, Move panel |
| misc/misc-5-command-palette | `ctrl k` palette scoped to the current thread, over the dimmed canvas |
| misc/misc-6-permission-inbox | Pending approvals across workspaces, decision history, request detail |
| misc/misc-7-settings-sheet | Settings as a sheet over the menu, on the Permissions page |

## Avoid

These were tried and rejected during review:

- Too much orange: orange fills, orange section backgrounds, large frame-coloured drawers or shelves.
- Mac traffic lights, and anything that looks like a terminal or TUI.
- AI-style glows, gradient highlights, soft glowing accents.
- Dashed lines, and circles at the ends of connection lines.
- Free bezier curves for connections (use boxy lines with rounded corners).
- A cartoonish look, or a look that copies Claude's own app too closely.
- UI that repeats itself: if two controls do the same job, keep one.
- Turn counters and other numbers that don't help a decision.
- Canvas styling (frame, folder windows, thumbnails of canvases) in the menu screens.
