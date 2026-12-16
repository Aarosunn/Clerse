# UX run plan (draft, owner says "go" to start)

Scope: `artifact/ux.html` + `ux-*` only. `before.html`, `before-menu.*` are frozen. Live artifact: "Clerse Artifact" `6845c3a4-91e3-4d35-a306-6faa45b79f5b`. State when written (2026-12-15): live `1797396266-c182`, commit `24d78a5`.
When approved this plan replaces "How to work with me" for the run (CLAUDE.md "Approved autonomous runs"). Guardrails and hard rules still apply.

## Run rules
- Only the main session edits `ux.html`. The side session may queue, not edit.
- One concern per step: change, headless check, publish, commit (`artifact(ux): ...`), next. Every step reverts alone.
- Stop only for hard-to-reverse calls. Everything else: pick the recommended option and note it.
- Builders and reviews on claude2, at most 2 at a time (protect-main-quota rule).
- End: run record in `docs/status/PROGRESS.md` and the updates artifact (below).

## Decisions assumed (owner did not object; change them and the run follows)
1. Card/Views header tails end ~16px before the first button (cards and the Views window `—`).
2. A folded branch hides and docks as `‹n/N›` on the message it forked from; no chip left in the section.
3. A section is a row of chat tiles plus one Views column. Open branches are chat tiles; the right column holds Views only.
4. Section and its chat share one name; renaming either renames both.
5. A card dragged out of the Views window becomes a loose, unlinked View; the chain stays inert (`LINKING_ON = false`) until told otherwise. Dropping it back re-tiles it.

## Work, in order
**A. Fixes**
1. Tail gap: card file-header tail too close to its `—`/chain buttons and to the Views window `—`.
2. Minimized View: it already stays reachable from the radial (owner). ALSO add a stub for it inside the Views window. Show BOTH ways in the review. (Owner wrote "implement both, show both"; this is the reading used. Confirm if it meant something else.)
3. Regression check script (`scripts/ux-check.js`): asserts the fixed bugs below, console clean, at 3 window sizes.
4. Check what already persists on reload (sizes, gutters). Make fold state (Views window, section) use the same mechanism.
5. Glide: Views fold, section fold, tile reflow and drops animate (FLIP). No snapping.

**B. Drag and drop**
6. File header is the handle for every window and card. Drop shows an insertion marker; tiles glide into place.
7. Main chat is the section's anchor: not draggable out; moves with its section; still resizable by the gutter.
8. View cards drag out and float (loose), drag back in re-tiles.
9. Branch tiles: drag per decision 3 (needs batch 2 item 2).

**C. Rename**
10. Section and every window: double-click the title, inline edit, Enter saves, Esc cancels, empty reverts. Shared section/chat name (decision 4).

**D. Undo**
11. Drag, fold, rename go through the existing `UNDO` stack.

**E. Batch 2** (from the side queue, 2026-12-15, `docs/status/live-progress.md` Inbox "UX batch 2"; owner said not to queue it before the run starts):
1. One `‹ n/N ›` switcher left of your message for retry, edit and branch (extends ADR 0016).
2. Drag a version out of it = its own chat tile in the section.
3. Hover action row: yours = retry, edit, copy, branch; reply = copy, hide, edit, branch.
4. Hide a reply = one line, click expands.
5. Edit a reply: display only, "edited" mark, toggle shows the original.
6. Remove the right-side branch ring and the `f` key.
7. Branches leave the section tiles; right column = Views only.
Plus: folding a branch docks it on its message switcher (decision 2).

**Stretch (not promised):** tabs below a min size, a new window splitting the focused tile, dragging a window into another section, sections without a chat. Window-size variants. Keys stay a separate track.

## Fixed bugs that must not come back (the regression check asserts these)
- Views cards: one border colour, no lit selected card.
- The box's top border runs under the file header. Mechanism: header tab `top: -2px` (not `transform`: the tab's open animation overrides it) plus a 2px `.tf-head::after` line (z-index 9, `right: 12px`) drawn over the content. Scrolled text must not show above that line.
- File headers: short (28px), grey (`#262422`, like a resting chat/branch tab); header ends before the chain button (`max-width: calc(100% - 72px)`).
- Chain button: clickable, does nothing (`LINKING_ON`), hover keeps the same chain icon (no blank square).
- Card scroll does not chain to the chat behind it (`overscroll-behavior: contain` on `.tp-body`).
- Fold buttons: Views window `—` at the far right (aligned over the cards' `—`), section `—` top right above the frame; unfold restores the layout exactly.
- Start size: chat ~52% of the section, Views column wider, panel weight 1.5 vs branch 1.2; card titles not truncated at 1600x1000.

## How to test headless (the shared MCP browser is often locked by another session)
- `cd artifact && python3 -m http.server 8766 &`
- playwright-core: `/home/aaron/.npm/_npx/e41f203b7505f1fb/node_modules/playwright-core`; browser: `~/.cache/ms-playwright/chromium_headless_shell-1259/chrome-headless-shell-linux64/chrome-headless-shell` (pass as `executablePath`).
- Load `http://localhost:8766/ux.html`, wait 6 s (splash), click the sidebar text "Canvas" to open the workspace. Views are `.tview.insec`; fold buttons `.vpmin`, `.smin`; scroll box `.tp-body`.
- Look at screenshots at deviceScaleFactor 2 to 4 before saying a visual is fixed. Sizes: 1600x1000, 1366x768, 1920x1080.
- Videos for the review: Playwright `recordVideo` (webm).

## Review deliverable: "Clerse UX updates" artifact (new, private)
One card per change:
- before and after screenshots side by side; a short looping video for each animation
- a "what to check" line and a tick box (saved in the page), plus a "copy my notes" button that gives paste-back text
- commit hash and live version
- top of page: regression check result and the 3-window-size matrix
- the minimized-View change shows BOTH ways (radial and in-window stub)
