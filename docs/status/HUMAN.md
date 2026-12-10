# Needs a human

Things the overnight agent could not do or decide alone. Nothing needed sudo.

## Decisions to review (each is an ADR; all marked "pending owner review")
- [ ] **ADR 0001** — pivot to daemon + GPUI, and 8 deviations from SPEC (AskUserQuestion via
      `can_use_tool` not a hook; resume always `--fork-session`; node `status` column; reject-when-busy
      instead of a queue; Linux/macOS only; allow-always held in daemon memory).
- [ ] **ADR 0002** — plain upstream `gpui 0.2.2` instead of `bezel-canvas` (it is a full editor with its
      own keymap and GPUI fork). `Cargo.lock` pins `libc 0.2.189` / `mio 1.2.0` for gpui 0.2.2.
- [ ] **ADR 0003** — socket trust model: any same-user process (incl. the agent's own Bash) could answer
      permission prompts over the socket. Accepted for v0; `CLERSE_*` is scrubbed from the child env.
- [ ] **ADR 0004** — UI rebuild decisions (D1–D9) and **B1**: the daemon spawns claude with
      `--permission-mode manual` so a global `defaultMode: auto` can't bypass the permission bridge.
- [ ] **Protocol additions** beyond SPEC §5.2: `turn.cancel`, events `node_created`, `node_updated`,
      `tool_result`, `permission_resolved`; `branch.create` takes `project_id` (+ optional `parent_id`).
      Run 6 (now on `main`, see `docs/spec/PROTOCOL.md` and ADRs 0005, 0006): `turn.resend`; `turn.send`
      options `model`, `effort`, `permission_mode`; `context.usage` and the `context_usage` event;
      node fields `finished_at`, `end` (EndReason), `api_status`, `resend_of`, `effort`,
      `permission_mode`, `resume_fallback`; `ToolCall.started_at` / `finished_at` / `permission`;
      `tool_use_id` on permission requests; `outcome` on `permission_resolved`. Changed meaning:
      `cost_usd` on a node and on the `result` event is now THIS turn's cost (the CLI's total minus the
      resumed session's), with the cumulative total in `session_cost_usd`; rows from before keep the
      cumulative number. Also: `settings.set global/model` is now validated.

- [ ] **ADR 0007 (btw): a side question relies on the CLI's own deny, and read-only tools may run.** Option A flags
      (the chat's tool list, `--permission-prompts none`) keep the prompt cache; a recorded btw told to Write and
      `touch` was denied by the CLI itself (`fixtures/claude/aside_deny.ndjson`), but the bridge is never involved, and
      tools needing no approval (read-only, or covered by your own allow rules) run unseen in the working tree.
      Sign-off needed: this relaxes SPEC §4.4 for btw only.
- [ ] **Protocol additions, run5-ports (run 6):** `chat.update`, `project.update`, `project.list {include_trashed}`, event
      `project_updated` (crosses projects), `aside_deleted`, `turn.cancel {node_id?}` (`{}` still stops every turn), the
      namespaced permission `request_id` (`<node_id>:<cli id>`), `Project` fields `starred` / `collection` / `state` /
      `trashed_at`, node chat-metadata fields, settings `global/max_concurrent_turns`, `global/max_live_processes`,
      `global/live_idle_secs`; `Author` / `ItemState` gained an `unknown` value for newer daemons. `project.add` of a
      trashed path restores it. ADRs 0008, 0009 (persistent sessions: `--resume-session-at`, one live `claude` per
      branch tip).
- [ ] **Protocol removals, H1 port batch (new Hub, artifact menu.js has no Trash and no star):** the run-6 line
      above is no longer the current contract. Removed: `project.list {include_trashed}` (now `{}`, every project,
      archived ones included), `Project.starred` / `trashed_at`, the chat `starred` / `trashed_at` fields,
      `chat.update` / `project.update` `starred`, `ItemState::trashed` (a stale `"trashed"` reads as `archived`),
      and the trashed-path restore of `project.add` (it now restores an archived path). Migration 0017 turns
      trashed workspaces and chats into archived ones and drops the two columns. Review the current
      `docs/spec/PROTOCOL.md`.
- [ ] **Protocol additions, attach/btw (run 6):** `turn.send.attachments`, `attachment.get`, `content.attachments`;
      `aside.ask/list/cancel/delete` and events `aside_updated`, `aside_delta`.

- [ ] **Plan mode writes a file without asking (review-4 #1, recorded in `fixtures/claude/plan.ndjson`).** In
      `--permission-mode plan` the CLI wrote `~/.claude/plans/plan-<name>.md` itself, with no `can_use_tool`
      request, so the write never reached the permission bridge; the plan came back as reply text (no
      `ExitPlanMode` card). Is that unasked plan-file write acceptable under "every tool approval goes through the
      bridge", or should plan mode be removed from the pill until the CLI asks? Clerse does not stop it today.
- [ ] **Clickable request-card options (run 3, group D).** The canvas card's y / a / n / d options now
      answer a click. Until now approvals were keys-only on purpose. A click goes through the same
      `ModalGuard` grace period and `key_modal` path as its key (`Workbench::click_decision`), only on the
      front request's card; a queued card and a question card do nothing. One difference from the keys:
      a click also answers while the composer has the focus. The menu / inbox decision buttons stay
      keys-only. Tests: `a_decision_click_*` in `crates/clerse-ui/src/app/workbench/tests/`.

## To do yourself
- [ ] **Port run night 1 (2026-12-08), calls for you:**
      (1) a plan-turn flag on `PermissionRequest` (protocol change; Waiting cannot tell a plan turn's request today);
      (2) held Waiting answers (the 5 s undo window) are lost if the app quits inside it;
      (3) the daemon's `note_activity` runs its query under the store mutex;
      (4) Hub undo matches a daemon answer to its in-flight step by call equality: a new action sending the same call as
      an in-flight undo/redo is taken for it (Hfix builder's doubt; the final review R-Hfix confirmed it as minor:
      `d d`, `u`, `ctrl-r` on one collection before the first answer swaps their answers; fix = key `Undo::in_flight`
      by the client request id, `app/client.rs:42` already assigns one);
      (5) Waiting's held-answer toasts are lowercase (`undid allowed once: …`) while the Hub stack says `Undid: …`;
      (6) Waiting's always-allow names the exact tool (`always allow Edit here`), departing from menu.js "edits";
      (7) Settings > Permissions keeps a Model row the artifact lacks (where the default model lives is undecided).
      (8) R-Hfix minor: the collapsed sidebar's hover bulge can pop back after `?` / Waiting / Settings closes
      (`MenuView::set_scene` keeps `side_on` while covered; clear it there); nit: `hub/live/settings.rs:165`
      `st.sheet.when = None` is redundant after `cover_list()`.
- [x] **Port run night 1, cleanup:** done 2026-12-08 (scratch, lane dev databases, stale trees, `target-t1`,
      misnamed H8a shots deleted; night 1 logs, page and shots moved to `target-port-run/night1/`; helpers stopped).
      Kept for run 2: worktrees `target-port-run/wt-B` / `wt-C` and their target dirs `target-B` / `target-C`
      (`git worktree remove` them if run 2 is dropped). External-account scripts: `target-port-run/bin/`.
- [ ] **Port run 2 (part C, 2026-12-08/10), calls and checks for you:**
      (1) **Fable review of all of part C's fixes owed** (you stopped the run before it): F1a-F5 since the F0 review,
      plus **other-family (Gemini) reviews owed** for F1a, F2a-F2e, F3, F4, F5 (Gemini out until 2026-12-15; these
      were reviewed by Claude Opus, same family).
      (2) Taste calls: C21u keeps branch lines after /clear (the artifact detaches them); C19u shows an empty "Add a
      description" row (artifact hides it); C12 keeps left popups shut in full screen (artifact opens them over the
      window); C14 leaves minimised Views in place (artifact stacks them).
      (3) F2c: a fan near the rail hangs off the window's own edge as in the artifact (reverses 62b81a1's inward
      shift); a chat flush against the rail has no reachable left fan until you pan. Wanted?
      (4) Not ported: the artifact's "working" mark at the end of a running thread (over 200 lines; C28). C3 chip
      thumbnails not drawn. An archived chat has no UI state (C26h finding).
      (5) e2e flakes (sleep-based waits; rerun passes, never loosened): mention Enter (most frequent; under load the
      reply can come back empty), first prompt not landing within 10 s while builders compile, expand put-back, C18
      attempts note-minimise, retry-hover (once, F2d). Splash skip timing in the script is also fragile (R-F2ab).
      (6) Commit 30b2f08 says "test(e2e)" but also re-applies 25c44b7 (Tidy's section box): left as is on main.
      (7) Old databases: branches made before the window marks (before 123fb26) could inherit their parent's Auto /
      Bypass; migrations 0024/0025 start them in Ask (F3, F4). `purge_deleted` still has no caller, so the purge-side
      fork marking only matters once a startup sweep calls it.
      (8) Leftover review minors (last batch's review R-F5 said ship): `plan::take_note` is still taken before the user
      node exists (a failed turn loses the plan-change note); a failed `take_deny_note` fails a turn whose user node is
      already sent; undo `give_up` per unwritten call untested for Steps; `turns_out` unwritten / disconnect removals
      untested; the fan rail check covers the left rail only. Earlier minors and nits: PROGRESS "batch F5".
      (9) Cleanup when you are done with run 2: worktrees `target-port-run/wt-B` / `wt-C` (lanes merged; `git
      worktree remove`), their target dirs `target-B` / `target-C`, branches `lane-b` / `lane-c`, the
      `refs/port-safe/*` refs, `target-port-run/tmp/`. Logs, briefs and shots are in `target-port-run/`.
- [ ] **Persistent processes (ADR 0009), run 6 / review-7:** (1) background shells now die with their parked process
      (killed, evicted, idle timeout, daemon stop): wanted? Recorded trigger: `fixtures/claude/bg_idle.ndjson`, a finished
      shell wakes the CLI into a paid, unseen turn; the daemon kills such a process at once and logs it. (2) The default
      `max_live_processes` stays 3 and is not backed by a memory measurement; set 0 to turn the pool off. (3) The
      `No message found with message.uuid` text comes from the binary's strings, not a recording
      (`fixtures/claude/gone_uuid.ndjson` is built from `gone.ndjson`). (4) Migration 0008 drops `asides.plan_base`
      (see "Run 7, your database" below). (5) A state string this build does not know (`ItemState::Unknown`)
      is still written back as `active`/`unknown` on save: keeping the raw string needs a protocol change (a data-carrying
      variant), not built.
- [ ] **Run 4 review** (2026-11-29; plans in `docs/archive/plans/`): drop permission-mode bypass (ADR 0006 rejected it,
      the pill has ask/plan only; CONFLICT: you want Ask/Plan/Auto/Bypass per your notes, so an ADR to bring it back is
      still to write); a key for New chat (ctrl-n is add-project). (Haiku spike calls: moot, real usage is allowed up to
      $50. Editable Note: see "Run 7 P3-fix".)
- [ ] Security findings to decide (`docs/archive/plans/audit-backend.md` I3, I4): "always allow" is per tool name (one Bash approves all
      Bash); `global/claude_bin` can be set by any socket client.
- [ ] **Use it for three real sessions** (SPEC §8 ship rule): `cargo build --release && target/release/clerse`.
- [ ] Review practice suggestion (CLAUDE.md): start with `crates/clerse-daemon/README.md`, then
      `drivers/claude/turn.rs` `Turn` (stream parsing + resume planning) and `control/permissions.rs` (timeout race).

- [ ] **Run 7 P2a (plan, ADR 0010 "As built")**: task list id per CHAT not per branch (forks keep finding their
      tasks; TaskList shows sibling branches' tasks); the `--tools` list incl. WebFetch; plans stored per node
      (snapshot at each branch point, migration 0009); the btw hint wording and the one-time "Plan changes from a
      side question" note attachment.
- [ ] **Run 7, your database**: the first v0.1 daemon start runs migrations 0008-0016 on
      `~/.local/share/clerse/clerse.db` (0008 never ran before 6c5eeb1 listed it). A backup was taken on
      2026-11-30 (`~/.local/share/clerse/backup-run7-20261130-2043`).
- [ ] **Run 7 P2c, btw -> branch resumes the btw's session** (replaces the P2b re-ask): btws no longer pass
      `--no-session-persistence` (ADR 0007 amendment: one transcript per btw on disk), the btw's session id is
      stored (migration 0012), and `aside.branch` makes the branch from the btw's question + answer with no model
      call; the next message resumes the btw session. Re-ask stays only as the fallback (cancelled/failed/old btws).
      Not checked against the real CLI: that a btw transcript resumes with `--fork-session` (lead smoke run).
- [ ] **Run 7 P2b, soft delete**: btws and branches are "mark deleted" + restore (`aside.delete` is now soft,
      `aside.restore`, `node.delete` / `node.restore`, migration 0011); chats reuse the existing trash
      (`chat.update state`), so `node.delete` refuses a root. Notes are Views, soft-deleted with
      `view.delete` / `view.restore`. `Store::purge_deleted(cutoff)` exists but nothing calls it (pick an age,
      e.g. 30 days, and a startup sweep; it is the one `#[allow(dead_code)]` left on purpose). Btws asked from a deleted branch stay in `aside.list`.

- [ ] **Run 7 P2c, Views in the DB** (ADR 0011 "As built"): migration 0013; `view.list/create/update/delete/restore`,
      `view_updated` / `view_deleted`. Deviations from the ADR text: tabs are a JSON column, the daemon does not
      create Views during a turn (clients do, on tool-row click), image tabs are inline base64, no geometry
      (window positions live in the canvas layout).

- [ ] **Run 7 P2c, inbox** (`inbox.list {since?}` -> pending + decided): no new table. The bridge already logs
      every `control_request` / `permission_resolved` in `events`; decided = those joined on `request_id`
      (migration 0015 only adds an index on `events(kind, created_at)`). "Who" is not stored: `timed_out` means the
      deadline, anything else the user (single-user socket, ADR 0003). If the event log is ever trimmed (lib.rs
      ponytail), keep these two kinds. Undo of y/a/n (spec 3) cannot unsend an answer: UI-only.
      Linked View -> context (item 7) also landed: attachments tagged with `view_id` (migration 0014).

- [ ] **Run 7 P2d, canvas layout** (`canvas.get/set`, backend item 9): one JSON blob per project in the settings
      table (`project:<id>/canvas_layout`), written whole, no migration. Camera + `{kind, id, x, y, w, h}` per
      chat/branch/View window. No event on set (a second UI sees it on its next `canvas.get`). The app saves it
      per workspace since run 7 P3 (0f1a08e).
- [ ] **Run 7 P2d, project picker** (item 10): `rfd` is not in the offline registry, but gpui's own
      `prompt_for_paths` already uses the desktop portal, so the fallback uses that (no new dependency). Bound to
      `ctrl-o` on the canvas (Normal mode); `ctrl-n` still opens the typed path field, which is also the last
      fallback (the Hub's "New workspace" opens the folder picker since run 7 P3). Decide whether `ctrl-n`
      becomes the picker too, and add `ctrl-o` to the help sheet. Not verified by hand (needs a desktop session): yazi in a real `$TERMINAL`, the portal
      dialog. A terminal that returns at once (`gnome-terminal`, `kitty --single-instance`) leaves no cwd file and
      reads as "cancelled"; `$TERMINAL` is split on whitespace. `$TERMINAL` is unset in this session.
- [ ] **Run 7 P2d, streaming writes** (item 11): the node row is no longer written per text delta. The store keeps
      a streaming node's text in memory (`Store::set_live_text`), every node read overlays it, and `save_node`
      drops it; rows are written at block end, on tool calls/results and at turn end (cancel and crash paths
      already save). Clean shutdown flushes it; a daemon crash (kill -9, power) loses the text since the last
      save, as agreed. Still one write per delta: `App::emit` inserts an `assistant_delta` row into `events`
      (lib.rs ponytail). Nothing reads those rows back, but SPEC (daemon section) says events persist "for
      replay", so dropping them is your call (one line in `App::emit`).

- [ ] **Run 7 P2 review fix, btw and the shared task list (sign-off: widens ADR 0007).** A btw runs with the
      chat's exact `--tools` (prompt cache) and the chat's task list (`CLAUDE_CODE_TASK_LIST_ID`), and Task tools
      never ask for permission. So a btw CAN run `TaskCreate` or `TaskUpdate {status: "deleted"}` (or a rename) on
      the chat's real list with no card; the only guard is the hint "Never create or delete tasks". The daemon now
      applies only status ticks to the stored plan and logs anything else (`plan.rs` `btw_tick`), so after such a
      call the Plan card and the CLI list disagree (a deleted task still shows; the chat's next `TaskUpdate` on it
      gets "Task not found"). Options: accept; drop the task-list env from btws (no ticks at all); or a btw-only
      `--tools` without TaskCreate (loses the cache, ADR 0007). The tick lands on the chat's newest reply (the
      tip), and only a turn sent from that reply gets the note.
- [ ] **Run 7 P3 (G5), undo for inbox decisions: hold, then send (lead default).** A sent
      `permission.respond` cannot be taken back (no daemon undo), so the Hub holds a y / a / n / N answer for
      4 to 5 s (5 ticks of the view's 1 s ticker, `hub::live::HOLD_TICKS`; the first tick can come at once) before sending it. While held
      the request reads as decided in the Hub ("u undo" on its Decided row) and `u` takes it back, `ctrl-r` holds
      it again. It is sent sooner when the request's own deadline is under 2 s away, and dropped when the request
      resolved elsewhere first. Costs: every Hub answer reaches Claude ~5 s later; the canvas card still shows the
      request during the hold (answering it there wins, the held answer is dropped); `u` takes back a held answer
      before any older Hub action (it is always the newest). Alternatives: send at once and make `u` a no-op with
      a status line; or a shorter hold. Canvas-card answers (y / a / n on the card) are not held.

- [ ] **Run 7 P3-fix, left out (partly done in port run 2, C2a).** Done: an image tab draws its picture; Add
      "Note" opens an empty, unlinked note View showing "Write a note". Left: the note editor itself (C2b); btw
      "Pin to viewer" notes are still read-only. (Hub Organize: decided, a v0.1.0 P1 item, V010-SPEC §9.)

## Known gaps (v0.5 candidates, not bugs)
- No IME composition; multi-select AskUserQuestion takes one answer.
- No canvas culling (every card drawn each frame); camera doesn't refit on resize.
- Fork shares the working directory (SPEC §4.3); one turn per chat, `global/max_concurrent_turns` (default 2) across chats (ADR 0008): two chats of one workspace can edit the same files at once.
- "Allow always" is per (project, tool): approving a tool in chat A also approves it in chat B of the same workspace (ADR 0001 #8, ADR 0008).
- The fake-claude replays a Write-deny fixture regardless of the decision; it proves wiring, not semantics.
- Per-branch CLI task lists (C27 Part 2, night-1 `244a110`) are NOT re-implemented. They need the daemon to write the CLI's own task files (`<tasks dir>/<list>/<id>.json`) to seed a new branch's list from the fork-point plan, and that file shape is not recorded anywhere in the repo (no fixture shows it; 244a110 took it from the owner's `~/.claude/tasks`, which this run may not read). Without the seed a per-branch list would lose the tasks a forked transcript names, so the per-chat list (ADR 0010 "As built", sibling-leak ceiling) stays. To do it (real tier, owner-approved): under the owner's normal login (no temp `CLAUDE_CONFIG_DIR`: a fresh one has no login, and credentials are never copied), run a real `TaskCreate` chat with a fresh `CLAUDE_CODE_TASK_LIST_ID`; sanitize the resulting `~/.claude/tasks/<list-id>/` into a fixture (owner does the copy: agents never read `~/.claude*`); then verify a daemon-seeded copy of it (e.g. a missing `.highwatermark` or missing fields) with a real `TaskList` / `TaskUpdate` turn on that list id before re-implementing with `CLERSE_TASKS_DIR`.
