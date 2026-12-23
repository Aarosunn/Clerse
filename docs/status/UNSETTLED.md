# Unsettled
Checked against the code on 2026-12-22 (headless runs: 2026-12-21). Remove a line when it is settled.
The owner answers these in the Tour (Clerse Artifact > Workhub > Tour, data in `docs/artifact/tour/items.js`). "tour: <id>" names
the item there; "Copy my answers" gives the same ids back. An answered item: act on it, then remove it here and there.

## Before v0.2.0
- (decided 2026-12-21: before the release, not now; in `docs/plans/next.md`) The pictures in `docs/media/`: five of the six show the old look. The README's text is done; its captions name the old pictures. (tour: readme)
- (deferred 2026-12-21: owner wants architectural changes first, then testing) One real task by the owner on a real display. (tour: real-task)
- (deferred 2026-12-21: depends on a later architecture change) Side question (btw): read-only tools and the user's own allow rules run unseen; only the CLI's deny stops writes. Sign off? `docs/spec/DECISIONS.md` (ADR 0007) (tour: btw-tools)

## To test by hand
- The agents list and window with several real agents running; one finished agent passes on fake Claude. `crates/clerse-ui/src/derive/sides.rs` (tour: agents-live)
- A btw branch's next message on the real CLI (`--resume` of the btw transcript with `--fork-session`); `dev/scripts/real/checks.py` scenario 14 stops before it. ADR 0007 (tour: btw-branch)
- Touchpad pinch and two-finger scroll. (tour: pinch)
- Integrated GPU is the default (`CLERSE_GPU=any` undoes it): keep, after a look on the real display? `crates/clerse-ui/src/app/gpu.rs` (tour: gpu-look)
- Feel and glide of dragging a section, a branch tile, a View out and back; the drops themselves pass headless. (tour: drag-feel)
- Folder picker: yazi in `$TERMINAL`, and the portal dialog. `crates/clerse-ui/src/hub/picker.rs` (tour: folder)

## App decisions
- A btw can tick (kept, owner 2026-12-05), create, rename or delete tasks on the chat's real list; only ticks reach the Plan card. Mirror the rest, or leave? `crates/clerse-daemon/src/features/plan.rs` (tour: btw-tasks)
- Any program running as you can set `global/claude_bin` over the socket. Accept or lock? `crates/clerse-daemon/src/communication/socket.rs` (tour: claude-switch)
- Hub answers wait 5 s so `u` can undo; quitting inside it drops them. Keep, or send at once? `HOLD_TICKS` in `crates/clerse-ui/src/hub/live/mod.rs` (tour: hub-undo)
- App-only texts, about 60 in the chat and 100 in Hub, Settings, btw and Views: which stay? `git show 8864c540:docs/status/app-only-text.md`, `app-only-text-hub.md` (tour: status-text)
- `/co` + Enter picks `/compact`, and a `code...` skill still comes before `/context`: skills are listed before Clerse's own commands. Change? `rank` in `crates/clerse-ui/src/chat/slash.rs` (tour: slash-match)
- The logo does not show in the dev app (owner, 2026-12-21; the artifact is fine). Not reproduced: the rail, Hub, splash, empty-chat and working marks all draw headless on the same build (2026-12-21 01:57), Intel GPU, scale 1.5, motion on. While Claude works only the cream eye shows, as designed. Needed: which logo, on which screen. (tour: logo-app)
- `purge_deleted` (hard delete of what was deleted before) is written and tested, but nothing calls it, and SPEC §11 says that deleted branches and btws are never purged. Keep it for later, or remove it? Its tests also hold the fork rule (ADR 0023). `crates/clerse-daemon/src/data/store/purge.rs`

## Artifact decisions
None open.

## Later
- Six app / page differences (tour: small-diffs): question card countdown and "decline"; full path on the edit card; two-finger scroll pans bare canvas; delete button on branch windows; left fan shut in full screen (`crates/clerse-ui/src/popups/radial.rs`); a dragged section keeps 140 px on screen, the page has no limit (`REACH_X` in `crates/clerse-ui/src/canvas/drag.rs`).
- One live text box (ADR 0004), or a full composer in every window (page)? (tour: live-boxes)
- Reply font: Geist 14 now, or the page's serif 16.5? (tour: reply-font)
- Icon column beside replies (59 px lane): keep or remove? (tour: icon-lane)
- Working mark brick and cream (page), or grey? (tour: work-mark)
- Hub size at display scale 1.5 matches the page: keep, or add a UI scale setting? (tour: hub-size)
- Italic code comments need an italic mono font: bundle one, or leave? (tour: code-italic)
- Keyboard, when that work starts: with two permission cards `y` answers only the oldest, which one should it be? `crates/clerse-ui/src/state/keys.rs`. A key for New chat? `ctrl-n` is add-project, same file (tour: keys)
- Approve ADR 0001 and ADR 0002, and read `docs/spec/PROTOCOL.md` once (it grew without your review)? (tour: founding)
- The `refs/port-safe/*` refs (`git for-each-ref refs/port-safe | wc -l`) and 4 `archive/*` tags: delete or keep? (tour: old-refs)
- Nine older previews: remove the ones already built? `docs/artifact/preview/previews.html` (tour: old-previews)
- `ux-check.js` 104/107 at 1600x1000: Views tab tail gap 42 px (wanted about 16); message actions and version switcher time out, maybe a stale check. (tour: ux-checks)
- Before the repo is published: the git history of the claude fixtures (commits before 2026-12-08's batch B4 of `api_error`, `aside_A`, `aside_deny`, `attach`, `bg_idle`, `btw_fork_notasks`, `btw_tasks`, `fork_at`, `multiturn`, `plan`, `plan_tasks`) still holds a `credential_expires_at`, a socket path, real rate-limit values and hook lines; the files themselves do not. Rewrite the history, or publish without it?

## To build
Not questions, so not in the Tour.
- Merge the theme gallery and menu fixture screens (you kept both). `crates/clerse-ui/theme/src/gallery`, `crates/clerse-ui/src/fixtures/menu`
- Task list per branch (now per chat): first copy a sanitized `~/.claude/tasks/<list>/` into a fixture. `docs/spec/DECISIONS.md` (ADR 0010)
