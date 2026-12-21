# Side-chat inbox

Side chats add lines here tagged `[to: main]`; main removes a line when it is handled. Open questions for the owner go to
`docs/status/UNSETTLED.md`, not here.

The Clerse Artifact (preview + deck) lives in `docs/artifact/` and at
https://claude.ai/artifact/Dsov1rxCvjp3Abk2fJqQ1G. Only the main chat publishes it.

## Inbox

Artifact batches approved by the owner on 2026-12-21. One subagent each, in order; the main chat reviews and commits each.

1. **Demo canvas, hide Before.** Demo stops being a bottom-bar toggle and becomes a "demo" canvas at the top of the Hub's
   Recent, always showing its own content (one branch, three Views). The page starts on Prefilled. The Before button is
   hidden; `versions/before/` stays untouched.
2. **Tour = the one review list.** Sources: `UNSETTLED.md`, this file, the owner's "Clerse fix round review" artifact, and
   features built but not tested (for example the new subagent view). Merge duplicates, check each against the code, list
   what was dropped. Every item is labelled Artifact or App: a plain question, 2-3 options with a recommended pick, a link or
   screenshot. Agents test first with fake Claude; App items for the owner get the open command, 2-5 mouse-only steps, the
   expected result, Works / Broken / Not sure and a note box; steps that spend quota are labelled. Sections, one open at a
   time, the rest collapsed to title and count: Before v0.1.0 (open first), App: test by hand, App: your call, Artifact: your
   call, Later, Done. One item at a time inside a section (Back / Skip / Next, "2 of 7"); each item in one section only;
   answers and place are saved. `UNSETTLED.md` stays the record. Then the fix round artifact is retired.
3. **Feature map as a Clerse canvas.** New Workhub entry "Feature map": full page, no border, pan and zoom, the real chat
   window design with plain text. Root "Clerse" -> areas -> features; plans branch off the feature they extend (or their area
   if new). Each window: name, 1-2 sentences, status (artifact / app / planned + version), an empty spot for a later visual
   demo. Opens on areas only; a click unfolds one. Version filter that highlights, say, v0.2.0. Data from
   `docs/feature-map.html`, refreshed, in its own data file; then the old page is retired.
