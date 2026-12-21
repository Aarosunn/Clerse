# Side-chat inbox

Side chats add lines here tagged `[to: main]`; main removes a line when it is handled. Open questions for the owner go to
`docs/status/UNSETTLED.md`, not here.

The Clerse Artifact (preview + deck) lives in `docs/artifact/` and at
https://claude.ai/artifact/Dsov1rxCvjp3Abk2fJqQ1G. Only the main chat publishes it.

## Inbox

## Queued batch (sent to the Clerse chat 2026-12-21; remove an item when it is done)
7. **Subagents design, what is left** (the design itself is in `ux` since 2026-12-21): the message box to an agent, once it is
   known how a message reaches a running agent; and the port to the app, a later batch.
19. **Background shells** (owner, through the side chat, 2026-12-21): the mockup is in the Preview screen, for the owner to judge; not in
    `ux` before the owner approves it. Open: when a shell finishes, does Claude react by itself (A) or does the owner choose (B)?
22. **Branches share the project's files**: two branches that both edit code can collide (noted with the owner, 2026-12-21; later).

## Owner's review of `ux` and the Feature map (remove a line when the owner has checked it)
- The section keeps its width when something opens; a dragged edge moves only the window beside it
- Views windows stack with tabs (Add > View makes a tab; drag one out to stand beside)
- Branches: only the Branch button or Ctrl + drag makes one, empty with your message in its box; `<1/2>` flips or drags one out; you
  continue what you see; retry and edit replace, `u` brings back; the arrow lights the message
- Accounts in the model picker, agents on any model (side chat)
- `/clear` with a branch open: every window stays in its place
- To decide: the delete button of a branch (hidden now) back or not; a new branch keeps its chat's model and account or not

Later, not in this session (owner, 2026-12-21):
- Feature map: the new layout and pictures
- Feature map: 12 demos of existing features, and 9 more (Hub, Composer, Notes, Pin as a note)
- Feature map: six planned demos (Neovim, dev servers, Codex/Gemini, agents helping each other, search all chats, story mode)
