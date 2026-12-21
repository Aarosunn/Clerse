# Unsettled
Open on 2026-12-20, checked against the code. Remove a line when it is settled. "(unchecked)" = not confirmed by reading.
Decisions also on https://claude.ai/artifact/5Gh9PVdxVgFitzH5Wjka7q are marked "(review page)".

## Safety choices
- Plan mode: the CLI writes `~/.claude/plans/` with no approval card. Accept, or drop Plan from the mode pill? `dev/fixtures/claude/plan.ndjson`
- Side question (btw): read-only tools run unseen, only the CLI's deny stops writes. Sign off? `docs/decisions/0007-side-questions-btw.md`
- A btw can create or delete tasks on the chat's real list; the Plan card then disagrees. Accept, or change? `crates/clerse-daemon/src/features/plan.rs:94`
- Any program running as you can set `global/claude_bin` over the socket. Accept or lock? `crates/clerse-daemon/src/comm/socket.rs:775`
- Hub answers wait 5 s so `u` can undo; quitting inside it drops them. Keep, or send at once? `crates/clerse-ui/src/hub/live/mod.rs:376`
- ADR 0004 B1 (always `--permission-mode manual`, so your global `auto` cannot skip the bridge): approve? `crates/clerse-daemon/src/drivers/claude/command.rs:85`
- Background shells die when their parked `claude` is killed or idles out. Wanted? `docs/decisions/0009-persistent-sessions.md`

## Decisions
(review page) Overnight run, what the app does now first:
- Reply font: Geist 14 now, or the page's serif 16.5?
- Icon column beside replies (59 px lane): keep or remove?
- About 60 app-only texts: keep or cut? `git show 8864c540:docs/status/app-only-text.md`
- Hub size at display scale 1.5 matches the page: keep, or add a UI scale setting?
- Keep the 3 MB gpui copy (pinch zoom), or drop it and lose pinch?
- Working mark brick and cream (page), or grey?
- Question card: keep countdown and "decline", or remove?
- Edit card: full path, or file name only?
- Two-finger scroll on bare canvas pans (page: nothing): keep or off?
- One live text box (ADR 0004), or a full composer in every window (page)?
- Branch windows keep a delete button (page: none): keep or remove?
- Italic code comments need an italic mono font: bundle one, or leave?
Not on the page:
- Hub, Settings, btw, Views texts you have not seen: `git show 8864c540:docs/status/app-only-text-hub.md`
- Integrated GPU is the default (`CLERSE_GPU=any` undoes it). Keep, after a look on your real display? `crates/clerse-ui/src/app/gpu.rs`
- Approve ADR 0001 and ADR 0002, and read `docs/spec/PROTOCOL.md` once (it grew without your review)?
- Subagents preview "not approved": approve? Does an agent open as a tile or a View? `docs/artifact/previews.html:890`
- May windows float outside sections? Decides whether the bottom bar's Section toggle goes. `docs/plans/parity.md`
- Two permission cards at once: `y` answers only the oldest. Which one should it answer? `crates/clerse-ui/src/state/keys.rs:414`
- Left fan stays shut in full screen (page opens it): keep? `crates/clerse-ui/src/popups/radial.rs:5`
- A key for New chat? `ctrl-n` is add-project. `crates/clerse-ui/src/state/keys.rs:340`
- 144 `refs/port-safe/*` refs and 4 `archive/*` tags: delete or keep?

## Known bugs
- `/pl` + Enter picks a `plugin...` skill before `/plan` when the CLI lists it first. `crates/clerse-ui/src/chat/slash.rs:224`
- From the app menu the daemon may not find `claude` (no `~/.local/bin`). `crates/clerse-daemon/src/main.rs:15`
- An unmarked draft counts as the chat's continuation in the daemon, not in the UI. `crates/clerse-ui/src/derive/windows.rs:104`
- The approval timer stops while the computer sleeps, the shown deadline does not. `crates/clerse-daemon/src/control/permissions.rs:255`
- A turn that fails to start loses the "plan changed by a side question" note. `crates/clerse-daemon/src/drivers/claude/turn.rs:1622`
- gpui can panic at start if modifier keys arrive before the keymap (seen twice). `crates/vendor/gpui/src/platform/linux/wayland/client.rs:1338`
- (unchecked) Collapsed sidebar hover can pop back after `?`, Waiting or Settings closes. `crates/clerse-ui/src/hub/view/mod.rs:520`
- (unchecked) A dragged section keeps 140 px reachable; does the page let it follow? `crates/clerse-ui/src/canvas/drag.rs:46`
- (unchecked) A btw transcript resuming with `--fork-session` on the real CLI. `docs/decisions/0007-side-questions-btw.md`
- (unchecked) Backtick does not toggle the switcher bar while Before has focus. `docs/artifact/switcher.js:69`
- (unchecked) Logo picker: wordmark marks were blank for you; needs the console error.

## To build
- Merge the theme gallery and menu fixture screens (you kept both). `crates/clerse-ui/theme/src/gallery`, `crates/clerse-ui/src/fixtures/menu`
- Task list per branch (now per chat): first copy a sanitized `~/.claude/tasks/<list>/` into a fixture. `docs/decisions/0010-tools-allowlist-task-tools.md`
- Composer image chips show an icon, not the page's thumbnail. `crates/clerse-ui/theme/src/components/composer.rs:317`
- Hand test, not on the review page: drag a section tab, a branch tile onto the brick box, a View out and back; `×` on a branch then `u`; glide timings.
- Folder picker by hand: yazi in your `$TERMINAL`, and the portal dialog. `crates/clerse-ui/src/hub/picker.rs`
