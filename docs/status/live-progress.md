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
