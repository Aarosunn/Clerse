# Side-chat inbox

Side chats add lines here tagged `[to: main]`; main removes a line when it is handled. Open questions for the owner go to
`docs/status/UNSETTLED.md`, not here.

The Clerse Artifact (preview + deck) lives in `docs/artifact/` and at
https://claude.ai/artifact/Dsov1rxCvjp3Abk2fJqQ1G. Only the main chat publishes it.

## Inbox

## Queued batch (sent to the Clerse chat 2026-12-21; remove an item when it is done)
7. **Subagents design, what is left** (the design itself is in `ux` since 2026-12-21): the message box to an agent, once it is
   known how a message reaches a running agent; and the port to the app, a later batch.
9. **Many Views windows** (owner, 2026-12-21). "Add view" opens a new Views window in the selected section (today it only
   highlights the one there). A window can hold cards from different branches and other chats. Selecting a chat or branch
   highlights the cards it owns, in whichever window; selecting a card highlights its whole Views window. Minimize closes the
   window completely, cards kept inside, and puts a small round symbol at the section's top right, one per window; a click brings
   it back. The section's own minimize button goes. Views open only when the user clicks something: a clicked file or diff goes to
   the Views window used last in that section (minimized: it comes back; none: a new one).
12. **Deferred by the owner (2026-12-21): six more planned features as clickable demos**, like Terminal and Workflows: Neovim, dev servers, Codex/Gemini, agents
   that help each other, search all chats, story mode.
13. **Dragging a message looks as good as dragging a window** (owner, 2026-12-21). Ctrl + drag of a reply (becomes a note View)
   and of your own message (becomes a branch): a miniature of what it will become follows the pointer, and the orange box shows
   where it lands, home when over nothing, with the same glide (`winDrag` in `versions/ux/index.html`).
15. **One agents window per chat, agents as tabs** (owner, 2026-12-21; replaces a window per agent). Agents of the same chat share one
    window and switch by the header tabs; another chat or branch has its own agents window. Brief: `.runs/briefs/UX8.md`.
16. **Remove Plan from the artifact** (owner, 2026-12-21; ADR 0023). The mode pill has two modes, auto (default) and bypass: drop
    `plan` from `PMODES` and its two CSS lines (`button.pmode[data-m="plan"]`), so a click toggles auto and bypass. Remove the
    `/plan` slash command (the `plan` row in the native commands and in `SLASH_ROWS`) and every "Plan mode" wording (tooltips,
    the `/` list, help text). Ask is already absent. Leave the task Plan card and the progress ring alone: they are not the mode.
    The app side is a later port batch (ADR 0023 lists it). No other artifact-only work is waiting from the 2026-12-21 talks.

The owner said go on 2026-12-21: 9 and 13 are being built in that order, then 15 (10 and 8 are done). 12 is deferred: start it only when the owner asks.
