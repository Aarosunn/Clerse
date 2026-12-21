# Needs a human

Open items agents could not do or decide alone, newest first. The 12 decisions, the chat-side texts and the hand test
are also on the owner's review page (https://claude.ai/artifact/5Gh9PVdxVgFitzH5Wjka7q). Remove an item once resolved.

## Overnight run 3 and the owner fix round (2026-12-19/20)
The run's report was deleted on 2026-12-20 after its open items were moved here (full text in git history at
498868e6: `docs/status/overnight-run-report.md`). The 12 decisions, each with what the app does now and the other option:
- [ ] 1. **Reply text font:** the page uses a serif at 16.5 px; app keeps Geist 14 (earlier call). Keep, or the page's serif.
- [ ] 2. **Icon column beside replies:** the page has none; kept (one icon opens one View), costs a 59 px lane in narrow
      windows. Keep, or remove.
- [ ] 3. **Composer status line and the other app-only texts** (about 60: "turn done · $…", "streaming…"): all kept, list in
      `git show 8864c540:docs/status/app-only-text.md`. Keep, or cut per list. The Hub, Settings, btw and Views texts
      (`git show 8864c540:docs/status/app-only-text-hub.md`) are NOT on the review page: the owner has not seen them.
- [ ] 4. **Hub size at display scale 1.5:** matches the page. Keep, or add a UI scale setting to go smaller.
- [ ] 5. **Vendored gpui** (`crates/vendor/gpui`, 3 MB, for pinch zoom): kept. Keep, or drop the copy and lose pinch.
- [ ] 6. **Working mark colour:** brick and cream as the page (was grey). Keep, or grey.
- [ ] 7. **Question card:** countdown and a "decline" answer, which the page lacks; kept because requests really time out.
      Keep, or remove.
- [ ] 8. **Edit permission card** shows the full path (page: file name only). Keep, or file name.
- [ ] 9. **Two-finger scroll on bare canvas pans** (page: nothing). Keep, or off.
- [ ] 10. **Composer in unselected windows:** page shows a full composer in each, ADR 0004 has one live input; kept ADR 0004.
      Keep, or follow the page.
- [ ] 11. **Branch windows keep a delete button** (the page has none); kept. Keep, or remove.
- [ ] 12. **Italic for code comments:** needs an italic mono font bundled; not bundled. Bundle one, or leave.

Other open items from that report:
- [ ] **`/pl` + Enter** picks a skill named `plugin...` over `/plan` when the real CLI lists one first (list order).
- [ ] **Section dragged past the window edge** stops with 140 px reachable (row C18); the page lets it follow the pointer.
- [ ] **Integrated GPU is the default** (`CLERSE_GPU` overrides: `any`, `nvidia`, `amd`, `intel`). In headless sway the
      Intel-only path tore frames; a real display was not checked. Compare feel against RAM and start-up.
- [ ] **Frame-time target missed:** render p50 per frame is about the same (0.19 ms). What remains is laying out every
      visible window on each pan frame (about 35% of a 20-tile frame); worth a batch only if panning 20 tiles feels slow.
- [ ] **Not checked:** 41 parity rows cannot be driven headless (animation timings, system file picker, OS drag and drop,
      wheel scrolling); gpui 0.2.2 panics if the compositor sends key modifiers before a keymap (seen twice, only when the
      test harness relaunched the app).
- [ ] **Hand-test extras** (not on the review page): drag a section tab, drag a branch tile onto the brick landing box, drag
      a View card out of the Views window and back, drag the main chat tab past the section middle to flip sides; glide
      timings (fold 260 ms, layout reset 360 ms, first-message composer glide 420 ms, Expand `⤢` 320 ms); `×` on a branch
      tile then `u` restores it; click one of two chats and the other recedes to clay, **Focus** fades the rest to 0.18.

## Known bugs, not fixed
- [ ] **Restore after `/clear`, before any new message:** the split-off line keeps epoch 0 and resumes the cleared session.
- [ ] **App menu launch may not find `claude`:** the daemon uses the PATH it inherits, and a launcher that goes through
      systemd may lack `~/.local/bin`.
- [ ] **Unmarked drafts:** the daemon still counts one as the chat's continuation; the UI does not.

## Decisions to review
- [ ] **ADR 0001**: pivot to daemon + GPUI, and 8 deviations from SPEC (AskUserQuestion via `can_use_tool` not a
      hook; resume always `--fork-session`; node `status` column; reject-when-busy instead of a queue; Linux/macOS
      only; allow-always held in daemon memory).
- [ ] **ADR 0002**: plain upstream `gpui 0.2.2` instead of `bezel-canvas`. `Cargo.lock` pins `libc 0.2.189` /
      `mio 1.2.0` for it. (Since 2026-12-20 gpui is vendored with pinch gestures: `crates/vendor/gpui/CLERSE.md`, decision 5
      above.)
- [ ] **ADR 0003**: socket trust model: any same-user process (incl. the agent's own Bash) could answer permission
      prompts over the socket. Accepted for v0; `CLERSE_*` is scrubbed from the child env.
- [ ] **ADR 0004**: UI rebuild decisions (D1-D9) and **B1**: the daemon spawns claude with `--permission-mode manual`
      so a global `defaultMode: auto` cannot bypass the permission bridge.
- [ ] **ADR 0007 (btw): a side question relies on the CLI's own deny, and read-only tools may run.** The btw keeps
      the chat's tool list (`--permission-prompts none`) for the prompt cache; a recorded btw told to Write and `touch`
      was denied by the CLI itself (`dev/fixtures/claude/aside_deny.ndjson`), but the bridge is never involved, and tools
      needing no approval (read-only, or covered by your own allow rules) run unseen in the working tree. Sign-off
      needed: this relaxes SPEC §4.4 for btw only.
- [ ] **btw and the shared task list (widens ADR 0007).** A btw runs with the chat's `--tools` and task list
      (`CLAUDE_CODE_TASK_LIST_ID`), and Task tools never ask. So a btw can run `TaskCreate` or `TaskUpdate {status:
      "deleted"}` on the chat's real list with no card; the only guard is the hint "Never create or delete tasks". The
      daemon applies only status ticks to the stored plan and logs the rest (`plan.rs` `btw_tick`), so after such a
      call the Plan card and the CLI list disagree. Options: accept; drop the task-list env from btws (no ticks); or
      a btw-only `--tools` without TaskCreate (loses the cache).
- [ ] **Protocol review.** The contract grew far beyond SPEC §5.2 without your review: read the current
      `docs/spec/PROTOCOL.md` once. Points that changed meaning or removed things:
      - `cost_usd` on a node and on the `result` event is THIS turn's cost; the cumulative total is
        `session_cost_usd`; rows from before run 6 keep the cumulative number. `settings.set global/model` is validated.
      - Permission `request_id` is namespaced (`<node_id>:<cli id>`); `turn.cancel {node_id?}` (`{}` stops every
        turn); `Author` / `ItemState` have an `unknown` value for newer daemons.
      - Removed with the new Hub (H1, migration 0017): `project.list {include_trashed}`, `starred` / `trashed_at` on
        projects and chats, `ItemState::trashed` (a stale `"trashed"` reads as `archived`); `project.add` of an
        archived path restores it.
      - Added by run and ADR: run 6 (ADRs 0005, 0006, 0008, 0009: resend, per-turn model / effort / mode, context
        usage, concurrent turns, persistent sessions, attachments, `aside.*`); run 7 (ADRs 0010, 0011: plans, Views,
        inbox, canvas layout, soft delete); port runs (ADRs 0012-0016); run 3 (ADRs 0017-0022).
- [ ] **Plan mode writes a file without asking** (recorded in `dev/fixtures/claude/plan.ndjson`). In `--permission-mode
      plan` the CLI wrote `~/.claude/plans/plan-<name>.md` itself with no `can_use_tool` request, so the write never
      reached the bridge; the plan came back as reply text (no `ExitPlanMode` card). Acceptable under "every tool
      approval goes through the bridge", or remove plan mode from the pill until the CLI asks? Not stopped today.
- [ ] **Clickable request-card options.** The canvas card's y / a / n / d options answer a click (approvals were
      keys-only on purpose before). Same `ModalGuard` grace period and path as the key (`Workbench::click_decision`),
      front request's card only. One difference: a click also answers while the composer has the focus. Hub / inbox
      decision buttons stay keys-only.
- [ ] **Hub answers are held, then sent.** A sent `permission.respond` cannot be taken back, so the Hub holds a
      y / a / n / N answer about 5 s (`hub::live::HOLD_TICKS`) before sending; `u` takes it back, `ctrl-r` holds it
      again. Sent sooner when the request's deadline is under 2 s away; dropped when the request resolved elsewhere.
      Costs: every Hub answer reaches Claude ~5 s later; the canvas card still shows the request during the hold
      (answering there wins). Alternatives: send at once and make `u` a no-op with a status line; or a shorter hold.
- [ ] **Security findings** (2026-11 backend audit): "always allow" is per tool name (one
      Bash approves all Bash); `global/claude_bin` can be set by any socket client.

## To do yourself
- [ ] **Use it for three real sessions** (SPEC §8 ship rule): `cargo build --release && target/release/clerse`.
- [ ] **Review practice** (CLAUDE.md): start with `crates/clerse-daemon/README.md`, then `drivers/claude/turn.rs`
      `Turn` (stream parsing + resume planning) and `control/permissions.rs` (timeout race).
- [ ] **A key for New chat** (ctrl-n is add-project). `ctrl-o` opens the folder picker on the canvas: decide whether
      `ctrl-n` becomes the picker too, and add `ctrl-o` to the help sheet.
- [ ] **Folder picker, not verified by hand** (needs a desktop session): yazi in a real `$TERMINAL`, and the portal
      dialog (gpui's `prompt_for_paths`). A terminal that returns at once (`gnome-terminal`, `kitty
      --single-instance`) leaves no cwd file and reads as "cancelled"; `$TERMINAL` is split on whitespace.
- [ ] **Port run night 1 (2026-12-08), calls for you:**
      (1) a plan-turn flag on `PermissionRequest` (protocol change; Waiting cannot tell a plan turn's request today);
      (2) held Waiting answers (the 5 s undo window) are lost if the app quits inside it;
      (3) the daemon's `note_activity` runs its query under the store mutex;
      (4) Hub undo matches a daemon answer to its in-flight step by call equality: `d d`, `u`, `ctrl-r` on one
      collection before the first answer swaps their answers (minor; fix = key `Undo::in_flight` by the client
      request id, which `app/client.rs` already assigns);
      (5) Waiting's held-answer toasts are lowercase (`undid allowed once: …`) while the Hub stack says `Undid: …`;
      (6) Waiting's always-allow names the exact tool (`always allow Edit here`), not menu.js's "edits";
      (7) Settings > Permissions keeps a Model row the artifact lacks (where the default model lives is undecided);
      (8) the collapsed sidebar's hover bulge can pop back after `?` / Waiting / Settings closes (`MenuView::set_scene`
      keeps `side_on` while covered; clear it there); nit: in `hub/live/settings.rs` one `st.sheet.when = None` is
      redundant after `cover_list()`.
- [ ] **Port run 2 (part C, 2026-12-08/10), calls and checks for you:**
      (1) **Reviews owed:** a Fable review of all of part C's fixes (F1a-F5 since the F0 review; you stopped the run
      before it), and other-family (Gemini) reviews of F1a, F2a-F2e, F3, F4, F5 (they were reviewed by Claude Opus).
      (2) Taste calls: branch lines stay after /clear (the artifact detaches them); an empty "Add a description" row
      shows (artifact hides it); left popups stay shut in full screen (artifact opens them over the window).
      (3) A fan near the rail hangs off the window's own edge as in the artifact; a chat flush against the rail has no
      reachable left fan until you pan. Wanted?
      (4) Not ported: attachment chip thumbnails. An archived chat has no UI state.
      (5) e2e flakes (sleep-based waits; a rerun passes, never loosened): mention Enter (most frequent; under load the
      reply can come back empty), first prompt not landing within 10 s while builders compile, expand put-back,
      attempts note-minimise, retry-hover, splash skip timing.
      (6) Commit 30b2f08 says "test(e2e)" but also re-applies 25c44b7; on its own it fails e2e until `1749616`
      (bisecting lands there). Left as is on main.
      (7) Old databases: branches made before the window marks (before 123fb26) could inherit their parent's Auto /
      Bypass; migrations 0024/0025 start them in Ask. `purge_deleted` still has no caller, so the purge-side fork
      marking only matters once a startup sweep calls it.
      (8) Review minors left (R-F5 said ship): `plan::take_note` is taken before the user node exists (a failed turn
      loses the plan-change note); a failed `take_deny_note` fails a turn whose user node is already sent; undo
      `give_up` per unwritten call untested for Steps; `turns_out` unwritten / disconnect removals untested; the fan
      rail check covers the left rail only.
      (9) Cleanup still open: the `refs/port-safe/*` refs (144) and the 4 worktree branches tagged
      `archive/<name>` from the 2026-12-07 cleanup (delete or keep). Worktrees `wt-B` / `wt-C` and branches
      `lane-b` / `lane-c` were removed on 2026-12-20.
- [ ] **Persistent processes (ADR 0009):** (1) background shells die with their parked process (killed, evicted,
      idle timeout, daemon stop): wanted? Recorded trigger: `dev/fixtures/claude/bg_idle.ndjson`, a finished shell wakes
      the CLI into a paid, unseen turn; the daemon kills such a process at once and logs it. (2) The default
      `max_live_processes` stays 3 and is not backed by a memory measurement; 0 turns the pool off. (3) The `No
      message found with message.uuid` text comes from the binary's strings, not a recording
      (`dev/fixtures/claude/gone_uuid.ndjson` is built from `gone.ndjson`). (4) A state string this build does not know
      (`ItemState::Unknown`) is written back as `active` / `unknown` on save: keeping the raw string needs a protocol
      change (a data-carrying variant), not built.
- [ ] **Your database:** the first v0.1 daemon start ran migrations 0008-0016 on `~/.local/share/clerse/clerse.db`
      (0008 drops `asides.plan_base`). Backup from before: `~/.local/share/clerse/backup-run7-20261130-2043`.
- [ ] **Run 7 backend, as built (review; each differs from its first text):**
      - Plan (ADR 0010 "As built"): the task list id is per CHAT, not per branch (forks keep finding their tasks;
        TaskList shows sibling branches' tasks); `--tools` includes WebFetch; plans stored per node (snapshot at each
        branch point, migration 0009); the btw hint wording and the one-time "Plan changes from a side question" note.
        A btw's tick lands on the chat's newest reply, and only a turn sent from that reply gets the note.
      - btw -> branch resumes the btw's own session: btws no longer pass `--no-session-persistence` (ADR 0007
        amendment: one transcript per btw on disk); `aside.branch` makes the branch from the btw's question + answer
        with no model call. Re-ask stays as the fallback (cancelled / failed / old btws). Not checked against the real
        CLI: that a btw transcript resumes with `--fork-session`.
      - Soft delete: btws and branches are "mark deleted" + restore (`aside.delete` / `aside.restore`, `node.delete`
        / `node.restore`, migration 0011); `node.delete` refuses a root; notes are Views (`view.delete` /
        `view.restore`). `Store::purge_deleted(cutoff)` exists but nothing calls it: pick an age (e.g. 30 days) and a
        startup sweep. Btws asked from a deleted branch stay in `aside.list`.
      - Views in the DB (ADR 0011 "As built"): tabs are a JSON column; the daemon does not create Views during a turn
        (clients do, on tool-row click); image tabs are inline base64. Linked Views go into the context as
        attachments tagged with `view_id` (migration 0014).
      - Inbox (`inbox.list {since?}`): no new table; decided = the logged `control_request` / `permission_resolved`
        events joined on `request_id`. "Who" is not stored: `timed_out` means the deadline, anything else the user.
        If the event log is ever trimmed, keep these two kinds.
      - Canvas layout (`canvas.get/set`): one JSON blob per project in the settings table
        (`project:<id>/canvas_layout`), written whole. No event on set (a second UI sees it on its next `canvas.get`).
      - Streaming writes: a streaming node's text is kept in memory (`Store::set_live_text`) and written at block end,
        on tool calls / results and at turn end. A daemon crash (kill -9, power) loses the text since the last save,
        as agreed. Text deltas are no longer logged as event rows (ADR 0021).
- [ ] **Notes:** btw "Pin to viewer" notes are still read-only.

## Known gaps (not bugs)
- No IME composition; multi-select AskUserQuestion takes one answer.
- Fork shares the working directory (SPEC §4.3); one turn per chat, `global/max_concurrent_turns` (default 2) across
  chats (ADR 0008): two chats of one workspace can edit the same files at once.
- "Allow always" is per (project, tool): approving a tool in chat A also approves it in chat B of the same workspace
  (ADR 0001 #8, ADR 0008).
- The fake-claude replays a Write-deny fixture regardless of the decision; it proves wiring, not semantics.
- Per-branch CLI task lists (C27 part 2, night-1 `244a110`) are NOT re-implemented. They need the daemon to write the
  CLI's own task files (`<tasks dir>/<list>/<id>.json`) to seed a new branch's list from the fork-point plan, and that
  file shape is not recorded in the repo (244a110 took it from the owner's `~/.claude/tasks`, which agents may not
  read). Without the seed a per-branch list would lose the tasks a forked transcript names, so the per-chat list (ADR
  0010 "As built") stays. To do it (real tier, owner-approved): under the owner's normal login (no temp
  `CLAUDE_CONFIG_DIR`; credentials are never copied), run a real `TaskCreate` chat with a fresh
  `CLAUDE_CODE_TASK_LIST_ID`; the owner copies and sanitizes `~/.claude/tasks/<list-id>/` into a fixture; then verify
  a daemon-seeded copy (e.g. a missing `.highwatermark` or missing fields) with a real `TaskList` / `TaskUpdate` turn
  on that list id before re-implementing with `CLERSE_TASKS_DIR`.
