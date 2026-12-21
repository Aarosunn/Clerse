# Side-chat inbox

Side chats add lines here tagged `[to: main]`; main removes a line when it is handled. Open questions for the owner go to
`docs/status/UNSETTLED.md`, not here.

The Clerse Artifact (preview + deck) lives in `docs/artifact/` and at
https://claude.ai/artifact/Dsov1rxCvjp3Abk2fJqQ1G. Only the main chat publishes it.

## Inbox

## Planned batch (owner is collecting; not sent to the Clerse chat until they say so)
1. **Branch windows work like a chat.** In `docs/artifact/versions/ux/index.html` a branch window answers with one of three canned
   texts (`BR_REPLIES`, line ~3057, used at ~3164) as a plain paragraph, so it has none of the main chat's reply rows (tool cards,
   thinking, Views, plan, questions). The owner wants a branch to behave and look the same as a chat: same reply engine and rows,
   no shortcuts or differences. Check `demo.js` and the same code in v0.
2. **Section name editing overflows its header.** Renaming a section: the edit field extends outside the section's file header and
   feels wrong. Keep the edit inside the header. Owner's report, not yet looked at; check `ux` and v0.
3. **Rename a chat window.** The owner cannot rename a chat window in the artifact. Not yet looked at: find out whether it is
   missing or broken, and make it rename like the section and branch names do.
4. **Full screen window: zoom and fit.** (a) In full screen mode, zooming breaks the illusion of full screen (owner's words; what
   shows when zoomed has not been looked at yet). (b) The full-screen fit is too tight: it should be wider. Check both in `ux`
   and v0.
5. **Stack windows below the main chat.** The main chat is not in the tiling tree today: always the left (or right) column
   (`versions/ux/index.html:4820`, `:5124`). Wanted (owner, 2026-12-21): windows can stack **only below** the main chat, and the
   main chat is anchored to the top left. Not above it, not beside it as a stack. Origin: owner's 2026-12-16 "vertical stacking".
6. **Better drop preview and fade animations.** Owner: the preview of where a dragged window or View will drop, and its fade
   in/out, need better animation. Exact look not given; ask the owner (or show two options) before building. Covers windows,
   branches and View cards.
