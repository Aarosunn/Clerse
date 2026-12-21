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
19. **Background shells** (owner, through the side chat, 2026-12-21): the mockup is in the Preview screen, for the owner to judge; not in
    `ux` before the owner approves it. Open: when a shell finishes, does Claude react by itself (A) or does the owner choose (B)?
20. **Views windows stack with tabs** (owner, 2026-12-21), like the agents of a chat, to switch between them in one place. With
    a subagent of the main chat in `.runs/wt-tabs` (UX11), merged with item 18 afterwards.
21. **Branches are explicit** (discussed with the owner, 2026-12-21). With a subagent of the main chat in `.runs/wt-branch` (UX12).
    - Retry and edit replace; `u` brings the old back; no version is kept.
    - Only the Branch button or Ctrl + drag of your message makes a branch: empty, with that message in its box.
    - `<1/2>` flips between the chat and its branches in place, or drags one out to see it beside the chat. You continue what you see.
    - No "use this one". Later: branches share the project's files, so two that edit code can collide.

## Owner's review of `ux` and the Feature map (remove a line when the owner has checked it)
- Several Views windows with cards from any chat: again after items 18 and 20

Later, not in this session (owner, 2026-12-21):
- Feature map: the new layout and pictures
- Feature map: 12 demos of existing features
- Feature map: six planned demos (Neovim, dev servers, Codex/Gemini, agents helping each other, search all chats, story mode)
