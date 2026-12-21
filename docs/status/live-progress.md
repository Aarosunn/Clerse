# Side-chat inbox

Side chats add lines here tagged `[to: main]`; main removes a line when it is handled. Open questions for the owner go to
`docs/status/UNSETTLED.md`, not here.

The Clerse Artifact (preview + deck) lives in `docs/artifact/` and at
https://claude.ai/artifact/Dsov1rxCvjp3Abk2fJqQ1G. Only the main chat publishes it.

## Inbox

## Queued batch (sent to the Clerse chat 2026-12-21; remove an item when it is done)
7. **Subagents design, what is left** (the design itself is in `ux` since 2026-12-21): the message box to an agent, once it is
   known how a message reaches a running agent; and the port to the app, a later batch.
8. **A subagent's window is a chat window** (owner, 2026-12-21; after item 6, same file). It opens right of the chat, and it looks
   and works like a branch window (same size, same rows for text, tool lines and diffs), with the agent's own facts on top:
   status, task, steps, tool calls. The text box shows but is turned off, with a short note why (owner). Its "via main" label gets the same tab shape as the chat's "main" label (owner). No limit on open agent windows (owner; it was two). Today it is a narrow summary window (`agwin` in `versions/ux/index.html`).
9. **Many Views windows** (owner, 2026-12-21). "Add view" opens a new Views window in the selected section (today it only
   highlights the one there). A window can hold cards from different branches and other chats. Selecting a chat or branch
   highlights the cards it owns, in whichever window; selecting a card highlights its whole Views window. Minimize closes the
   window completely, cards kept inside, and puts a small round symbol at the section's top right, one per window; a click brings
   it back. The section's own minimize button goes. Views open only when the user clicks something: a clicked file or diff goes to
   the Views window used last in that section (minimized: it comes back; none: a new one).
10. **"Edited 3 files" does not list its files** when clicked, while "Read 3 files" does (owner, 2026-12-21, sample chat in `ux`).
12. **Deferred by the owner (2026-12-21): six more planned features as clickable demos**, like Terminal and Workflows: Neovim, dev servers, Codex/Gemini, agents
   that help each other, search all chats, story mode.
13. **Dragging a message looks as good as dragging a window** (owner, 2026-12-21). Ctrl + drag of a reply (becomes a note View)
   and of your own message (becomes a branch): a miniature of what it will become follows the pointer, and the orange box shows
   where it lands, home when over nothing, with the same glide (`winDrag` in `versions/ux/index.html`).

The owner said go on 2026-12-21: 10, 8, 9 and 13 are being built in that order. 12 is deferred: start it only when the owner asks.
