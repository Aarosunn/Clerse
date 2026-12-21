# Unsettled
Checked against the code and headless runs on 2026-12-21. Remove a line when it is settled.
The owner answers these in the Tour (Clerse Artifact > Workhub > Tour, data in `docs/artifact/tour/items.js`). "tour: <id>" names
the item there; "Copy my answers" gives the same ids back. An answered item: act on it, then remove it here and there.

## Before v0.1.0
- (decided 2026-12-21: look in the usual folders, then explain; in `docs/plans/next.md`, not built) From the app menu the daemon may not find `claude`. (tour: menu-launch)
- (decided 2026-12-21: all of it before the tag, not now; in `docs/plans/next.md`) README and `docs/media/` redo, and the desktop entry's "Keyboard-driven". (tour: readme)
- (deferred 2026-12-21: owner wants architectural changes first, then testing) One real task by the owner on a real display. (tour: real-task)
- (deferred 2026-12-21: depends on a later architecture change) Side question (btw): read-only tools and the user's own allow rules run unseen; only the CLI's deny stops writes. Sign off? `docs/spec/DECISIONS.md` (ADR 0007) (tour: btw-tools)

## To test by hand
- Subagent strip with several real agents running; one finished agent passes on fake Claude. `crates/clerse-ui/src/chat/agents.rs` (tour: agents-live)
- A btw branch's next message on the real CLI (`--resume` of the btw transcript with `--fork-session`); `dev/scripts/real/checks.py` scenario 14 stops before it. ADR 0007 (tour: btw-branch)
- Touchpad pinch and two-finger scroll. (tour: pinch)
- Integrated GPU is the default (`CLERSE_GPU=any` undoes it): keep, after a look on the real display? `crates/clerse-ui/src/app/gpu.rs` (tour: gpu-look)
- Feel and glide of dragging a section, a branch tile, a View out and back; the drops themselves pass headless. (tour: drag-feel)
- Folder picker: yazi in `$TERMINAL`, and the portal dialog. `crates/clerse-ui/src/hub/picker.rs` (tour: folder)

## App decisions
- ADR 0004 B1 (always `--permission-mode manual`, so a global `auto` cannot skip the bridge): approve? `crates/clerse-daemon/src/drivers/claude/command.rs:85` (tour: ask-mode)
- Plan mode: the CLI writes `~/.claude/plans/` with no approval card. Accept, or drop Plan from the mode pill? `dev/fixtures/claude/plan.ndjson` (tour: plan-file)
- A btw can tick (kept, owner 2026-12-05), create, rename or delete tasks on the chat's real list; only ticks reach the Plan card. Mirror the rest, or leave? `crates/clerse-daemon/src/features/plan.rs:94` (tour: btw-tasks)
- Any program running as you can set `global/claude_bin` over the socket. Accept or lock? `crates/clerse-daemon/src/communication/socket.rs:775` (tour: claude-switch)
- Hub answers wait 5 s so `u` can undo; quitting inside it drops them. Keep, or send at once? `crates/clerse-ui/src/hub/live/mod.rs:376` (tour: hub-undo)
- Background shells die when their parked `claude` is killed or idles out. Wanted? ADR 0009 (tour: bg-shells)
- App-only texts, about 60 in the chat and 100 in Hub, Settings, btw and Views: which stay? `git show 8864c540:docs/status/app-only-text.md`, `app-only-text-hub.md` (tour: status-text)
- `/pl` + Enter picks a `plugin...` skill before `/plan`: skills are listed first. Change? `crates/clerse-ui/src/chat/slash.rs:224` (tour: slash-match)

## Artifact decisions
- Subagents preview "not approved": approve? `docs/artifact/preview/previews.html:890` (tour: agents-design)
- Does an agent open as its own window or as a View? (tour: agents-open)
- The demo canvas (commit 1c1f1c37): as wanted? (tour: demo-canvas)
- Wordmark marks were blank for the owner; all three colours draw in headless Chrome with no console error. Still blank? (tour: logo)

## Later
- Six app / page differences (tour: small-diffs): question card countdown and "decline"; full path on the edit card; two-finger scroll pans bare canvas; delete button on branch windows; left fan shut in full screen (`crates/clerse-ui/src/popups/radial.rs:5`); a dragged section keeps 140 px on screen, the page has no limit (`crates/clerse-ui/src/canvas/drag.rs:46`).
- One live text box (ADR 0004), or a full composer in every window (page)? (tour: live-boxes)
- Reply font: Geist 14 now, or the page's serif 16.5? (tour: reply-font)
- Icon column beside replies (59 px lane): keep or remove? (tour: icon-lane)
- Working mark brick and cream (page), or grey? (tour: work-mark)
- Hub size at display scale 1.5 matches the page: keep, or add a UI scale setting? (tour: hub-size)
- Italic code comments need an italic mono font: bundle one, or leave? (tour: code-italic)
- Keep the 3 MB gpui copy (pinch zoom), or drop it and lose pinch? (tour: gpui-copy)
- Keyboard, when that work starts: with two permission cards `y` answers only the oldest, which one should it be? `crates/clerse-ui/src/state/keys.rs:414`. A key for New chat? `ctrl-n` is add-project, `keys.rs:340` (tour: keys)
- Approve ADR 0001 and ADR 0002, and read `docs/spec/PROTOCOL.md` once (it grew without your review)? (tour: founding)
- A repo's own `.claude/settings.json` hooks: `docs/plans/next.md` v0.2.0 (c). (tour: repo-hooks)
- 144 `refs/port-safe/*` refs and 4 `archive/*` tags: delete or keep? (tour: old-refs)
- Nine older previews: remove the ones already built? `docs/artifact/preview/previews.html` (tour: old-previews)
- `ux-check.js` 104/107 at 1600x1000: Views tab tail gap 42 px (wanted about 16); message actions and version switcher time out, maybe a stale check. (tour: ux-checks)

## Known bugs
Before or after v0.1.0? (tour: bugs)
- Collapsed sidebar: after Waiting closes, the label of the row that opened it stays out until the mouse moves (seen headless). `crates/clerse-ui/src/hub/view/mod.rs:520`
- A turn that cannot start shows "error error: …" above the text box (seen headless).
- An unmarked draft counts as the chat's continuation in the daemon, not in the UI. `crates/clerse-ui/src/derive/windows.rs:104`
- The approval timer stops while the computer sleeps, the shown deadline does not. `crates/clerse-daemon/src/control/permissions.rs:255`
- A turn that fails to start loses the "plan changed by a side question" note. `crates/clerse-daemon/src/drivers/claude/turn.rs:1622`
- gpui can panic at start if modifier keys arrive before the keymap (seen twice, headless without a keyboard). `crates/vendor/gpui/src/platform/linux/wayland/client.rs:1338`

## To build
Not questions, so not in the Tour.
- Merge the theme gallery and menu fixture screens (you kept both). `crates/clerse-ui/theme/src/gallery`, `crates/clerse-ui/src/fixtures/menu`
- Task list per branch (now per chat): first copy a sanitized `~/.claude/tasks/<list>/` into a fixture. `docs/spec/DECISIONS.md` (ADR 0010)
- Composer image chips show an icon, not the page's thumbnail. `crates/clerse-ui/theme/src/components/composer.rs:317`
