# Side-chat inbox

Side chats add lines here tagged `[to: main]`; main removes a line when it is handled. Open questions for the owner go to
`docs/status/UNSETTLED.md`, not here.

The Clerse Artifact (preview + deck) lives in `docs/artifact/` and at
https://claude.ai/artifact/Dsov1rxCvjp3Abk2fJqQ1G. Only the main chat publishes it.

## Inbox

## Queued batch (sent to the Clerse chat 2026-12-21; remove an item when it is done)
7. **Subagents design, what is left** (the design itself is in `ux` since 2026-12-21): the message box to an agent, once it is
   known how a message reaches a running agent; and the port to the app, a later batch.
18. **The section stretches** (owner's review, 2026-12-21): opening a card, a Views window or bringing one back must not widen the
    section when there is room; dragging the right edge or a gutter changes only the windows that touch it. With claude2 (UX10).
19. **Background shells** (owner, through the side chat, 2026-12-21): a mockup in the Preview screen; not in `ux` before the owner
    approves it. Open: does Claude react by itself when a shell finishes, or does the owner choose? With claude2 (SHELLS).
20. **Views windows stack with tabs** (owner, 2026-12-21), like the agents of a chat, to switch between them in one place. With
    a subagent of the main chat in `.runs/wt-tabs` (UX11), merged with item 18 afterwards.

## Owner's review of `ux` and the Feature map (remove a line when the owner has checked it)
- Several Views windows with cards from any chat: again after items 18 and 20
- Views open only when you click
- Replying on a branch goes back to that branch
- Clicking a Waiting entry selects the right chat

Later, not in this session (owner, 2026-12-21):
- Feature map: the new layout and pictures
- Feature map: 12 demos of existing features
- Feature map: six planned demos (Neovim, dev servers, Codex/Gemini, agents helping each other, search all chats, story mode)
