# Side-chat queue

Side chats add items here tagged `[to: main]`; remove an item when it is done. Open items only: the log up to
2026-12-20 is in git history (`git show 8864c540:docs/status/live-progress.md`).

The Clerse Artifact (preview + deck) lives in `docs/artifact/` and at
https://claude.ai/artifact/Dsov1rxCvjp3Abk2fJqQ1G. Only the main chat publishes it.

## To build
- [to: main] Rust: merge the theme gallery (`crates/clerse-ui/theme/src/gallery`) and the menu fixture screens
  (`crates/clerse-ui/src/fixtures/menu`) into one; the owner decided to keep both (C8). It probably lands in `clerse-ui`,
  since the theme crate cannot import it. The Hub uses `menu-1` as its backdrop and tests load these fixtures.
- [to: main] Daemon: a task list per branch instead of per chat. Blocked: see `HUMAN.md` "Known gaps".

## Waiting on the owner
- UX page: may windows float outside sections? This decides whether the bottom bar's Section toggle goes.
- UX page, not built: tiles that become tabs below a minimum size, sections without a chat.
- Subagents preview (`previews.html`, first entry): approve it? Does an agent open as a tile or as a View?
- Backtick does not toggle the switcher bar while the Before screen has focus; the fix likely edits a frozen file.
- Two requests waiting at once: `y` can answer neither (guard and selection disagree). Which one should it answer?
- Permission timeout can overrun after the computer sleeps: which clock should it use?
- Hub: a closed chat comes back only with `u`. Is that enough?
- Hub: the "Decided today" view is gone. Bring it back?
- Logo picker: wordmark marks were blank for the owner; never reproduced here, needs the browser console error.
