# Side-chat inbox

Side chats add lines here tagged `[to: main]`; main removes a line when it is handled. Open questions for the owner go to
`docs/status/UNSETTLED.md`, not here.

The Clerse Artifact (preview + deck) lives in `docs/artifact/` and at
https://claude.ai/artifact/Dsov1rxCvjp3Abk2fJqQ1G. Only the main chat publishes it.

## Inbox

## Queued batch (sent to the Clerse chat 2026-12-21; remove an item when it is done)
6. **Better drop preview and fade animations.** Owner: the preview of where a dragged window or View will drop, and its fade
   in/out, need better animation. Exact look not given; ask the owner (or show two options) before building. Covers windows,
   branches and View cards.
7. **Subagents design, what is left** (the design itself is in `ux` since 2026-12-21): the message box to an agent, once it is
   known how a message reaches a running agent; and the port to the app, a later batch.
8. **A subagent's window is a chat window** (owner, 2026-12-21; after item 6, same file). It opens right of the chat, and it looks
   and works like a branch window (same size, same rows for text, tool lines and diffs), with the agent's own facts on top:
   status, task, steps, tool calls. The text box shows but is turned off, with a short note why (owner). Today it is a narrow summary window (`agwin` in `versions/ux/index.html`).
